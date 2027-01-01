//! The posing of one stock survivor figure, natively: `GSPlayerFigure.set_motion` and `pose` are done here, and
//! `ZzFigure`'s `hold`, `fitted`, `show_box` (to build the crate), `show_defib` and `ZzPlayer`'s `_fitted_code` and `held_by_slot` are
//! asked only when what they read has changed. A figure or person with another script is called every frame.

use godot::classes::{Engine, Node, Node3D};
use godot::prelude::*;

use super::{GSSimZzPresent, box_pose, flag, int, name, object};
use crate::fitting_code;
use crate::stock::Stock;
use crate::zz_own::says_again;

/// The scripts whose posing methods are the ones read here.
const FIGURE_SCRIPT: &str = "/zz_figure.gd";
const PERSON_SCRIPT: &str = "/gs_humanoid_figure.gd";
/// `GSHumanoidFigure.AIM_LIMIT`.
const AIM_LIMIT: f64 = 1.15;
/// `ZeeWeaponNet.KIND_SWING`.
const SWING: i64 = 2;

/// The figures whose shot shoulders the gun. A class above adds its own `_kicked`; its `super` is the empty base.
static KICK: Stock = Stock::new("zz_figure.gd", &["_kicked"]);

/// A shot shoulders the gun for a moment (the carry's aim stance): nobody fires from the hip-low ready.
fn shoulder(figure: &Gd<Object>) {
    if name(figure, "_carry_kind") == StringName::default() {
        return;
    }
    let Some(mut carry) = object(figure, "person").and_then(|person| object(&person, "carry"))
    else {
        return;
    };
    #[cfg(feature = "figure")]
    {
        static POSE: Stock = Stock::new("gs_humanoid_carry_pose.gd", &["fired"]);
        if POSE.extends(&carry)
            && POSE.own(&carry) == 0
            && let Ok(mut pose) = carry
                .clone()
                .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
        {
            pose.bind_mut().fired();
            return;
        }
    }
    carry.call("fired", &[]);
}

/// What a frame's figures are queued as, for one `GSHumanoidFigureBatch.animate_all`.
#[derive(Default)]
pub(crate) struct Crowd {
    figures: VarArray,
    speeds: Vec<f64>,
    deltas: Vec<f64>,
}

impl Crowd {
    pub(super) fn animate(self, batch: &Variant) {
        if self.speeds.is_empty() {
            return;
        }
        let Ok(mut batch) = batch.try_to::<Gd<Object>>() else {
            return;
        };
        let count = self.speeds.len() as i64;
        let speeds = PackedFloat64Array::from(self.speeds.as_slice());
        let deltas = PackedFloat64Array::from(self.deltas.as_slice());
        #[cfg(feature = "figure")]
        if let Ok(driver) = batch
            .get("_queue_driver")
            .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
        {
            crate::figure_batch::GSSimFigureBatch::animate(
                driver,
                self.figures.upcast_any_array(),
                speeds,
                deltas,
                count,
            );
            return;
        }
        let with = [
            self.figures.to_variant(),
            speeds.to_variant(),
            deltas.to_variant(),
            count.to_variant(),
        ];
        batch.call("animate_all", &with);
    }
}

/// Everything `ZzFigure.hold` reads.
#[derive(PartialEq)]
pub(super) struct Held {
    person: Option<InstanceId>,
    carry: Option<InstanceId>,
    held: Option<InstanceId>,
    id: StringName,
    switching: bool,
    reloading: bool,
    holding: StringName,
    boxed: bool,
    defib: bool,
    action: Variant,
    own_legs: bool,
}

/// What a figure was last told.
#[derive(Default)]
pub(super) struct Posed {
    /// The inputs of the last `hold`, and what it left: the weapon's visibility and the person's arms.
    hold: Option<(Held, bool, i64)>,
    pack: Option<(Option<InstanceId>, i64, u64, bool)>,
    defib: Option<(Option<InstanceId>, Option<InstanceId>, bool)>,
}

/// The mirrored weapon of one player, as `held_by_slot` last answered it.
pub(super) struct Mirrored {
    dealt: Array<StringName>,
    slot: i64,
    id: StringName,
}

fn id_of(of: &Option<Gd<Object>>) -> Option<InstanceId> {
    of.as_ref().map(Gd::instance_id)
}

impl GSSimZzPresent {
    fn script_is(&self, of: &Gd<Object>, _file: &str) -> bool {
        let Some(script) = of.get_script() else {
            return false;
        };
        let key = script.instance_id();
        if let Some(known) = self.stock.borrow().get(&key) {
            return *known;
        }
        let path = script.get_path().to_string();
        let stock = [FIGURE_SCRIPT, PERSON_SCRIPT]
            .iter()
            .any(|f| path.ends_with(f));
        self.stock.borrow_mut().insert(key, stock);
        stock
    }

    fn stock_figure(&self, figure: &Gd<Object>) -> bool {
        self.script_is(figure, FIGURE_SCRIPT)
    }

    /// The person of a stock figure, when it is stock too.
    fn stock_person(&self, figure: &Gd<Object>) -> Option<Gd<Object>> {
        if !self.stock_figure(figure) {
            return None;
        }
        object(figure, "person").filter(|p| self.script_is(p, PERSON_SCRIPT))
    }

    /// `GSPlayerFigure.set_motion`.
    pub(crate) fn set_motion(
        &self,
        figure: &mut Gd<Object>,
        motion: &Dictionary<GString, Variant>,
    ) {
        let Some(mut person) = self.stock_person(figure) else {
            figure.call("set_motion", &[motion.to_variant()]);
            return;
        };
        let said = |key: &str| {
            motion
                .get(&GString::from(key))
                .is_some_and(|v| v.booleanize())
        };
        let downed = said("downed");
        person.set("_motion", &motion.to_variant());
        person.set("sprinting", &said("sprinting").to_variant());
        person.set("downed", &downed.to_variant());
        person.set("propped", &(downed && said("propped")).to_variant());
        person.set("seated", &said("seated").to_variant());
        person.set("driving", &said("driving").to_variant());
        if let Some(aim) = motion.get(&GString::from("aim")) {
            let aim = aim.try_to_relaxed::<f64>().unwrap_or(0.0);
            let aim = if aim.is_finite() { aim } else { 0.0 };
            person.set("aim_pitch", &aim.clamp(-AIM_LIMIT, AIM_LIMIT).to_variant());
            person.set("_view_pitch", &aim.to_variant());
        }
    }

    /// `GSPlayerFigure.pose`; with a crowd the person is queued on it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pose(
        &self,
        figure: &mut Gd<Object>,
        at: Vector3,
        yaw: f64,
        speed: f64,
        batch: &Variant,
        crowd: Option<&mut Crowd>,
    ) {
        let stock = self.stock_figure(figure);
        let person = object(figure, "person");
        let spatial = figure.clone().try_cast::<Node3D>().ok();
        let native = person
            .as_ref()
            .is_none_or(|p| self.script_is(p, PERSON_SCRIPT));
        let (true, true, Some(mut spatial)) = (stock, native, spatial) else {
            figure.call(
                "pose",
                &[
                    at.to_variant(),
                    yaw.to_variant(),
                    speed.to_variant(),
                    batch.clone(),
                ],
            );
            return;
        };
        spatial.set_global_position(at);
        spatial.set_rotation(Vector3::new(0.0, yaw as f32, 0.0));
        let Some(mut person) = person else { return };
        figure.set("_posed", &true.to_variant());

        // `GSHumanoidFigure.frame_delta`.
        let posed = int(&person, "_posed_frame");
        let now = Engine::singleton().get_process_frames() as i64;
        let frames = if posed < 0 { 0 } else { now - posed };
        person.set("_posed_frame", &now.to_variant());
        let step = person
            .clone()
            .try_cast::<Node>()
            .ok()
            .filter(|n| n.is_inside_tree())
            .map_or(0.0, |n| n.get_process_delta_time());
        let delta = (step * frames as f64).clamp(0.0, 0.1);

        match (batch.try_to::<Gd<Object>>(), crowd) {
            (Ok(_), Some(crowd)) => {
                crowd.figures.push(&person.to_variant());
                crowd.speeds.push(speed);
                crowd.deltas.push(delta);
            }
            (Ok(mut batch), None) => {
                batch.call(
                    "add",
                    &[person.to_variant(), speed.to_variant(), delta.to_variant()],
                );
            }
            (Err(_), _) => {
                #[cfg(feature = "figure")]
                if let Ok(driver) = person
                    .get("_batch_driver")
                    .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
                {
                    crate::figure_batch::GSSimFigureBatch::animate(
                        driver,
                        varray![&person].upcast_any_array(),
                        PackedFloat64Array::from(&[speed][..]),
                        PackedFloat64Array::from(&[delta][..]),
                        1,
                    );
                    return;
                }
                person.call("animate", &[speed.to_variant(), delta.to_variant()]);
            }
        }
    }

    /// `ZzFigure.hold`, asked again only when what it reads or what it left changed.
    pub(super) fn hold(
        &self,
        figure: &mut Gd<Object>,
        id: StringName,
        switching: bool,
        reloading: bool,
        own_legs: bool,
    ) {
        let with = [
            id.to_variant(),
            switching.to_variant(),
            reloading.to_variant(),
        ];
        if !self.stock_figure(figure) {
            figure.call("hold", &with);
            return;
        }
        let read = |figure: &Gd<Object>| {
            let person = object(figure, "person");
            let held = object(figure, "held");
            let key = Held {
                person: id_of(&person),
                carry: id_of(&person.as_ref().and_then(|p| object(p, "carry"))),
                held: id_of(&held),
                id: id.clone(),
                switching,
                reloading,
                holding: name(figure, "holding"),
                boxed: flag(figure, "box_in_hands"),
                defib: flag(figure, "defib_in_hands"),
                action: person.as_ref().map_or(Variant::nil(), |p| p.get("action")),
                own_legs,
            };
            // Your own legs hide the weapon after this, so its visibility says nothing there.
            let visible = !own_legs && held.as_ref().is_some_and(|h| flag(h, "visible"));
            let arms = person.as_ref().map_or(0, |p| int(p, "hold"));
            (key, visible, arms)
        };
        let now = read(figure);
        let key = figure.instance_id();
        if self
            .figures
            .borrow()
            .get(&key)
            .is_some_and(|p| p.hold.as_ref() == Some(&now))
        {
            return;
        }
        figure.call("hold", &with);
        let mut left = read(figure);
        if own_legs {
            left.1 = false;
        }
        // A hand that could not be built is tried again next frame.
        let done = left.0.held.is_some() || id == StringName::default();
        self.figures.borrow_mut().entry(key).or_default().hold = done.then_some(left);
    }

    /// The weapon in the hand was used `times` since the last frame.
    pub(super) fn fired(&self, figure: &mut Gd<Object>, times: i64, kind: i64) {
        let drawn = object(figure, "held").is_some_and(|held| flag(&held, "visible"));
        if self.stock_figure(figure) {
            crate::gs_weapon::zee::held::fired(figure, times, kind);
        } else {
            figure.call("fired", &[times.to_variant(), kind.to_variant()]);
        }
        if drawn && times > 0 && kind != SWING && KICK.extends(figure) {
            shoulder(figure);
        }
    }

    /// `ZzFigure.fitted`, asked only where it would do something.
    pub(super) fn fitted(&self, figure: &mut Gd<Object>, code: i64) {
        if self.stock_figure(figure) {
            let Some(held) = object(figure, "held") else {
                return;
            };
            if name(figure, "holding") == StringName::default()
                || (int(figure, "_fit_code") == code
                    && name(&held, "_id") == name(figure, "_fit_for"))
            {
                return;
            }
        }
        figure.call("fitted", &[code.to_variant()]);
    }

    /// `ZzFigure.show_box`: a stock figure's built crate is posed here.
    pub(super) fn show_box(
        &self,
        figure: &mut Gd<Object>,
        carried: i64,
        fraction: f64,
        out: Variant,
    ) {
        let with = [carried.to_variant(), fraction.to_variant(), out.clone()];
        if self.stock_figure(figure) {
            let now = (
                id_of(&object(figure, "_pack")),
                carried,
                fraction.to_bits(),
                out.booleanize(),
            );
            let mut figures = self.figures.borrow_mut();
            let posed = figures.entry(figure.instance_id()).or_default();
            if now.0.is_some() && posed.pack == Some(now) {
                return;
            }
            posed.pack = Some(now);
            drop(figures);
            if now.0.is_some() {
                box_pose::pose(figure, carried, fraction, now.3);
                return;
            }
        }
        figure.call("show_box", &with);
    }

    /// `ZzFigure.show_defib`.
    pub(super) fn show_defib(&self, figure: &mut Gd<Object>, active: bool) {
        if self.stock_figure(figure) {
            let now = (
                id_of(&object(figure, "person")),
                id_of(&object(figure, "_defib")),
                active,
            );
            let mut figures = self.figures.borrow_mut();
            let posed = figures.entry(figure.instance_id()).or_default();
            if now.1.is_some() && posed.defib == Some(now) {
                return;
            }
            posed.defib = Some(now);
        }
        figure.call("show_defib", &[active.to_variant()]);
    }

    /// `ZzPlayer._fitted_code` of `id`, the weapon in `arsenal`'s current slot.
    pub(super) fn fitted_code(
        &self,
        player: &mut Gd<Object>,
        arsenal: &Gd<Object>,
        id: &StringName,
    ) -> i64 {
        let ask = |player: &mut Gd<Object>| {
            let with = [arsenal.to_variant(), id.to_variant()];
            player
                .call("_fitted_code", &with)
                .try_to_relaxed::<i64>()
                .unwrap_or(0)
        };
        if says_again(player, &["_fitted_code"]) {
            return ask(player);
        }
        let slot = arsenal
            .get("_slots")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|slots| slots.get(&arsenal.get("_current")))
            .and_then(|slot| slot.try_to::<Gd<Object>>().ok());
        let Some(slot) = slot else { return 0 };
        if object(&slot, "fitting").is_none() {
            return 0;
        }
        fitting_code::resolve(&self.fittings, arsenal, &slot, &Callable::invalid())
    }

    /// `ZzPlayer.held_by_slot` of a mirrored body, asked again when what was dealt or the slot changed.
    pub(super) fn held_by_slot(&self, player: &mut Gd<Object>, slot: i64) -> StringName {
        let dealt = player
            .get("dealt")
            .try_to::<Array<StringName>>()
            .unwrap_or_default();
        if says_again(player, &["held_by_slot"]) {
            return crate::zz_client_fx::hands_watch::by_slot(
                player,
                &dealt.to_variant(),
                &slot.to_variant(),
            );
        }
        let key = player.instance_id();
        if let Some(m) = self.mirrored.borrow().get(&key)
            && m.slot == slot
            && m.dealt == dealt
        {
            return m.id.clone();
        }
        let id = crate::zz_client_fx::hands_watch::by_slot(
            player,
            &dealt.to_variant(),
            &slot.to_variant(),
        );
        let seen = Mirrored {
            dealt: dealt.duplicate_shallow(),
            slot,
            id: id.clone(),
        };
        self.mirrored.borrow_mut().insert(key, seen);
        id
    }
}
