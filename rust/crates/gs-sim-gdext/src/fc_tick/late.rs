//! Fatal Contact's last per-tick and per-frame script work: the lazy makers, gear sounds, held weapons, the crowd's
//! frame, the player fill, sight and the jail. Classes are asked of the calling script first, then the class list.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{ClassDb, Node3D, ProjectSettings, ResourceLoader, Time};
use godot::prelude::*;

use super::hulls::GSSimFcHulls;
use super::probe::Probe;
use super::{as_object, float, int, object, path};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcLate {
    // Every call takes `&self`: a game's override run from one may call the stock rule, on this same object.
    classes: RefCell<HashMap<String, Gd<Object>>>,
}

fn script_of(of: &Gd<Object>) -> Option<Gd<Object>> {
    as_object(&of.get_script().to_variant())
}

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn name(value: &str) -> Variant {
    StringName::from(value).to_variant()
}

fn call_static(class: &Option<Gd<Object>>, method: &str, args: &[Variant]) -> Variant {
    class
        .clone()
        .map(|mut class| class.call(method, args))
        .unwrap_or_default()
}

/// Charges one section to `FcFrameProbe`, whoever records.
fn charge(probe: Option<Gd<Object>>, section: impl FnOnce(&mut Probe)) {
    if let Some(probe) = probe {
        section(&mut Probe::new(probe));
    }
}

fn constant(class: &Option<Gd<Object>>, field: &str) -> Variant {
    class
        .as_ref()
        .map(|class| class.get(field))
        .unwrap_or_default()
}

fn instantiate(class: &str) -> Option<Gd<Object>> {
    as_object(&ClassDb::singleton().instantiate(class))
}

/// Whether `art`'s script is `class` or extends it.
fn is_a(art: &Variant, class: &Option<Gd<Object>>) -> bool {
    let Some(class) = class else {
        return false;
    };
    let mut at = as_object(art).and_then(|art| script_of(&art));
    while let Some(mut script) = at {
        if script == *class {
            return true;
        }
        at = as_object(&script.call("get_base_script", &[]));
    }
    false
}

impl GSSimFcLate {
    /// The script `class_name`, as `on`'s own constant of that name or the project's global class.
    fn class(&self, on: &Option<Gd<Object>>, class_name: &str) -> Option<Gd<Object>> {
        if let Some(found) = on.as_ref().and_then(|on| as_object(&on.get(class_name))) {
            return Some(found);
        }
        let kept = self.classes.borrow().get(class_name).cloned();
        if kept.is_some() {
            return kept;
        }
        for row in ProjectSettings::singleton()
            .get_global_class_list()
            .iter_shared()
        {
            if row
                .get("class")
                .is_some_and(|c| c.stringify() == class_name)
            {
                let file = row.get("path")?.stringify();
                let loaded = ResourceLoader::singleton().load(&file)?.upcast::<Object>();
                self.classes
                    .borrow_mut()
                    .insert(class_name.to_string(), loaded.clone());
                return Some(loaded);
            }
        }
        None
    }

    /// `FcSideLoops.make_native`, as `on` knows the loops.
    fn side_native(&self, on: &Option<Gd<Object>>, class: &str, method: &str) -> Variant {
        let loops = self.class(on, "FcSideLoops").or_else(|| {
            let dir = on.as_ref()?.get("resource_path").stringify().get_base_dir();
            let file = dir.path_join("fc_side_loops.gd");
            Some(ResourceLoader::singleton().load(&file)?.upcast::<Object>())
        });
        call_static(&loops, "make_native", &[name(class), name(method)])
    }
}

/// `of.field`, made by `make` on first use.
fn kept(of: &mut Gd<Object>, field: &str, make: impl FnOnce() -> Variant) -> Variant {
    let have = of.get(field);
    if !have.is_nil() && as_object(&have).is_some() {
        return have;
    }
    let made = make();
    of.set(field, &made);
    made
}

#[godot_api]
impl GSSimFcLate {
    #[func]
    fn drops_native(&self, mut drops: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.drops_native");
        let on = script_of(&drops);
        kept(&mut drops, "_tick_native", || {
            self.side_native(&on, "GSSimFcDrops", "tick")
        })
    }

    #[func]
    fn rewinder(&self, mut unlag: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.rewinder");
        let on = script_of(&unlag);
        kept(&mut unlag, "_rewind", || {
            call_static(&self.class(&on, "FcShownRows"), "make", &[])
        })
    }

    #[func]
    fn kill_rows(&self, mut pov: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.kill_rows");
        kept(&mut pov, "_rows", || {
            instantiate("GSSimFcKillviewRows").to_variant()
        })
    }

    #[func]
    fn held_side(&self, mut gate: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.held_side");
        if gate.get("_held_side").is_nil() {
            gate.call("load_fired_queue", &[]);
        }
        gate.get("_held_side")
    }

    #[func]
    fn roster(
        &self,
        mut targets: Gd<Object>,
        registry: Variant,
        behaviours: Variant,
    ) -> Variant {
        crate::calls::hit("GSSimFcLate.roster");
        let roster = targets.get("_roster");
        if !roster.is_nil() {
            targets.call("_file", &[registry, behaviours]);
        }
        roster
    }

    #[func]
    pub(super) fn roster_ready(&self, mut reads: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.roster_ready");
        if object(&reads, "_native").is_none() {
            let on = script_of(&reads);
            let tunables = self.class(&on, "FcPlayerTunables");
            let mut made = crate::roster_reads::GSSimRosterReads::new_gd();
            let plain = Callable::invalid();
            made.bind_mut().setup(plain);
            if let Some(tunables) = tunables {
                made.bind_mut().set_sizes(tunables);
            }
            reads.set("_native", &made.to_variant());
        }
        let passes = int(&reads.get("passes"));
        reads.set("passes", &(passes + 1).to_variant());
        reads.get("_native")
    }

    #[func]
    pub(super) fn spacing_native(&self, mut spacing: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.spacing_native");
        let on = Some(spacing.clone());
        if !spacing.get("_looked").booleanize() {
            spacing.set("_looked", &true.to_variant());
            let file = spacing.get("PATH").stringify();
            if ResourceLoader::singleton().exists(&file)
                && let Some(stock) = ResourceLoader::singleton().load(&file)
            {
                let mut stock = stock.upcast::<Object>();
                spacing.set("_stock", &stock.to_variant());
                if spacing.get("spacing").is_nil() {
                    let made = stock.call("new", &[]);
                    spacing.set("spacing", &made);
                }
            }
        }
        if spacing.get("_missing").booleanize() || spacing.get("spacing").is_nil() {
            return Variant::nil();
        }
        if object(&spacing, "_native").is_none() {
            let gs = self.class(&on, "GSSim");
            if !call_static(&gs, "has", &[name("bot_spacing")]).booleanize() {
                spacing.set("_missing", &true.to_variant());
                return Variant::nil();
            }
            let state = self.class(&on, "GSFpsState");
            let Some(mut made) = instantiate("GSSimBotSpacing") else {
                return Variant::nil();
            };
            made.call("stock_state", &[state.to_variant()]);
            spacing.set("_native", &made.to_variant());
        }
        let Some(mut native) = object(&spacing, "_native") else {
            return Variant::nil();
        };
        static SPACING: crate::stock::Stock =
            crate::stock::Stock::new("gs_bot_spacing.gd", &["pushes", "nudge", "_tie"]);
        let mut asked = spacing.get("spacing");
        let told = native.get("asked");
        if as_object(&asked).is_none_or(|own| SPACING.own(&own) == 0) {
            asked = Variant::nil();
        } else if told != asked {
            // Says once why this spacing is asked in script.
            let hooks = self.class(&on, "GSNativeHooks");
            call_static(
                &hooks,
                "overridden",
                &[
                    asked.clone(),
                    spacing.get("_stock"),
                    spacing.get("HOOKS"),
                    "bot_spacing".to_variant(),
                ],
            );
        }
        if told != asked {
            native.set("asked", &asked);
        }
        native.to_variant()
    }

    /// The bots' tick, made once with what it reads, and told to the mind and the world.
    #[func]
    pub(super) fn bot_tick_native(&self, mut threads: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.bot_tick_native");
        if object(&threads, "_native").is_some() {
            return threads.get("_native");
        }
        let on = Some(threads.clone());
        let made = self.side_native(&on, "GSSimFcBotTick", "think_all");
        let Some(mut native) = as_object(&made) else {
            return Variant::nil();
        };
        threads.set("_native", &made);
        let bots = self.class(&on, "FcBots");
        let mind = constant(&bots, "Mind");
        let world = constant(&bots, "World");
        let mut setup = VarDictionary::new();
        setup.set("bots", &bots.to_variant());
        setup.set("mind", &mind);
        setup.set("threads", &threads.to_variant());
        for (key, class) in [
            ("coast", "FcBotCoast"),
            ("state", "FcBotState"),
            ("roster_setup", "FcRosterSetup"),
            ("think_all", "FcBotThinkAll"),
            ("think_lib", "GSBotThinkAll"),
            ("brain", "GSBotBrain"),
            ("probe", "FcFrameProbe"),
            ("walk_told", "FcWalkTold"),
            ("log", "GSLog"),
            ("commands", "FcBotCommands"),
            ("cost", "GSFrameCost"),
            ("phases", "FcNativePhases"),
            ("move_command", "GSFpsCommand"),
            ("fire_command", "GSWeaponCommand"),
            ("settings", "GSBotSettings"),
            ("player", "FcPlayer"),
            ("objective", "GSBotObjective"),
            ("contact", "GSBotContact"),
            ("contact_table", "GSBotContactTable"),
            ("weapon_def", "GSWeaponDef"),
        ] {
            let found = self.class(&on, class);
            setup.set(key, &found.to_variant());
        }
        let fire = self.class(&on, "GSWeaponCommand");
        let movement = self.class(&on, "GSFpsCommand");
        let phases = self.class(&on, "FcNativePhases");
        setup.set("attack", &constant(&fire, "BUTTON_ATTACK"));
        setup.set("sprint", &constant(&movement, "BUTTON_SPRINT"));
        setup.set("phase_bots", &constant(&phases, "BOTS"));
        setup.set("us_think", &constant(&phases, "US_THINK"));
        for (key, field) in [
            ("teleport_jump", "TELEPORT_JUMP"),
            ("gun_beat", "GUN_CHECK_EVERY"),
            ("cook_sec", "COOK_SEC"),
            ("give_up_sec", "THROW_GIVE_UP_SEC"),
            ("coast_moves", "_COAST_MOVE"),
            ("coast_fires", "_COAST_FIRE"),
            ("contacts", "FcBotContacts"),
            ("points", "FcControlPoints"),
            ("chest", "CHEST"),
            ("stagger_above", "AUTO_STAGGER_ABOVE"),
            ("personas_off", "PERSONAS_OFF"),
        ] {
            setup.set(key, &constant(&bots, field));
        }
        setup.set("world", &world);
        native.call("setup", &[setup.to_variant()]);
        for (at, field) in [(mind, "taker"), (world, "ticker")] {
            if let Some(mut at) = as_object(&at) {
                at.set(field, &made);
            }
        }
        made
    }

    #[func]
    fn world_ticker(&self, world: Gd<Object>, content: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.world_ticker");
        if object(&world, "ticker").is_none() {
            let file = content
                .get("resource_path")
                .stringify()
                .get_base_dir()
                .path_join("fc_bot_threads.gd");
            if let Some(threads) = ResourceLoader::singleton().load(&file) {
                self.bot_tick_native(threads.upcast::<Object>());
            }
        }
        world.get("ticker")
    }

    #[func]
    fn player_work(&self, mut net: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.player_work");
        if net.get("_shared_work").is_nil() {
            let on = Some(net.clone());
            let hooks = self.class(&on, "GSNativeHooks");
            let step = call_static(
                &hooks,
                "make",
                &[
                    name("GSSimFcPlayerTick"),
                    "players do not tick".to_variant(),
                ],
            );
            let work = call_static(
                &hooks,
                "make",
                &[
                    name("GSSimNetPlayerWork"),
                    "players take no input and do not tick".to_variant(),
                ],
            );
            if let (Some(mut stepper), Some(mut worker)) = (as_object(&step), as_object(&work)) {
                let probe = self.class(&on, "FcFrameProbe");
                stepper.call("setup", &[probe.to_variant()]);
                let command = call_static(&self.class(&on, "FcNetCommand"), "native", &[]);
                worker.call("input_by", &[command, name("run"), true.to_variant()]);
                let sync = self.class(&on, "GSFpsNetSync");
                worker.call("step_by", &[step, name("simulate"), sync.to_variant()]);
                net.set("_shared_work", &work);
            }
        }
        net.get("_shared_work")
    }

    #[func]
    fn arms_frame(&self, mut arms: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.arms_frame");
        let class = "GSSimFcArms";
        if !arms.call("bind_native", &[]).booleanize() || !ClassDb::singleton().class_exists(class)
        {
            return Variant::nil();
        }
        let Some(mut made) = instantiate(class) else {
            return Variant::nil();
        };
        made.call("setup", &[arms.get("GloveCuff")]);
        made.to_variant()
    }

    #[func]
    fn release_crowd(&self, mut state: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.release_crowd");
        state.set("_crowd_lod", &Variant::nil());
        state.set("_team_follow", &Variant::nil());
        if let Ok(planes) = state.get("_crowd_planes").try_to::<Array<Plane>>() {
            let mut planes = planes;
            planes.clear();
        }
        state.set("_crowd_ids", &PackedInt64Array::new().to_variant());
    }

    #[func]
    pub(crate) fn open_figures(&self, mut figure: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.open_figures");
        let batching = figure.get("figure_batch").booleanize();
        if batching && figure.get("_batch_script").is_nil() {
            let on = Some(figure.clone());
            let api = self.class(&on, "GSAddonApi");
            let level = call_static(&api, "build_level", &["gs_player_char".to_variant()]);
            if int(&level) >= int(&figure.get("FIGURE_BATCH_LEVEL")) {
                let newer = self.class(&on, "FcNewerApi");
                let batch = call_static(&newer, "script_of", &[name("GSHumanoidFigureBatch")]);
                figure.set("_batch_script", &batch);
            }
        }
        if let Some(mut figures) = object(&figure, "_figures") {
            let script = if batching {
                figure.get("_batch_script")
            } else {
                Variant::nil()
            };
            #[cfg(feature = "figure")]
            if let Ok(mut native) = figures
                .clone()
                .try_cast::<crate::fc_client::figure::GSSimFcFigures>()
            {
                native.bind_mut().open(script);
                return;
            }
            figures.call("open", &[script]);
        }
    }

    #[func]
    pub(crate) fn equip_held(&self, mut body: Gd<Object>, id: StringName, remote: bool) {
        crate::calls::hit("GSSimFcLate.equip_held");
        let t_equip = usec();
        let on = script_of(&body);
        let Some(mut held) = object(&body, "held") else {
            return;
        };
        // Somebody else's reload is heard from their gun (fc-weapons API 90); the player's own view model voices theirs.
        held.set("reload_heard", &remote.to_variant());
        let table = self.class(&on, "AwWeaponArtTable");
        let art = table
            .as_ref()
            .and_then(|table| {
                let rows = table.get("_table").try_to::<VarDictionary>().ok()?;
                if rows.is_empty() || table.get("_built_pending").booleanize() {
                    return None;
                }
                Some(rows.to_variant())
            })
            .unwrap_or_else(|| call_static(&table, "table", &[]))
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|table| table.get(&id))
            .unwrap_or_default();
        body.set("_held_fitted", &(-1i64).to_variant());
        let visual = self.class(&on, "AwWeaponVisual");
        if is_a(&art, &visual) {
            held.call("equip", &[art]);
        } else {
            held.call("clear", &[]);
        }
        if body.has_method("_tick_held") {
            body.call("_tick_held", &[]);
        }
        let probe = self.class(&on, "FcFrameProbe");
        charge(probe, |clock| clock.add("r_held_equip", t_equip));
    }

    #[func]
    pub(crate) fn fit_held(&self, mut body: Gd<Object>, id: StringName, code: i64) {
        crate::calls::hit("GSSimFcLate.fit_held");
        let on = script_of(&body);
        let Some(mut held) = object(&body, "held") else {
            return;
        };
        let attach = self.class(&on, "FcAttach");
        held.set("attachments", &call_static(&attach, "catalogue", &[]));
        crate::gs_weapon::aw_view::model_fitting(&mut held, code);
        body.set("_held_fitted", &code.to_variant());
        static RANGE: crate::stock::Stock =
            crate::stock::Stock::new("fc_player_body.gd", &["_range_held"]);
        if RANGE.own(&body) != 0 {
            body.call("_range_held", &[]);
        } else {
            let distance = float(&body.get("held_draw_range"));
            if distance > 0.0
                && let Ok(model) = held.clone().try_cast::<Node3D>()
            {
                for mut part in model
                    .find_children_ex("*")
                    .type_("GeometryInstance3D")
                    .owned(false)
                    .done()
                    .iter_shared()
                {
                    part.set("visibility_range_end", &distance.to_variant());
                }
            }
        }
        let quiet = if id.is_empty() || code == 0 {
            false
        } else {
            let mut result = false;
            if let Some(mut catalogue) = object(&held, "attachments")
                && let Some(base) = crate::gs_weapon::aw_view::model_definition(&held)
                && crate::gs_weapon::fitting::bits(&mut catalogue, &base) <= 32
                && let Some(fit) = crate::gs_weapon::fitting::decode(&mut catalogue, &base, code)
                && let Some(def) =
                    crate::gs_weapon::fitting::fitted(&catalogue, &base, &fit.get("_fitted").to())
            {
                result = def
                    .get("params")
                    .to::<VarDictionary>()
                    .get("suppressed")
                    .is_some_and(|v| v.booleanize());
            }
            result
        }
        .to_variant();
        body.set("_held_suppressed", &quiet);
        let meta = StringName::from(
            constant(&attach, "SUPPRESSED_META")
                .stringify()
                .to_string()
                .as_str(),
        );
        held.set_meta(&meta, &body.get("_held_suppressed"));
        if let Some(mut weapons) = object(&body, "weapons") {
            weapons.set_meta(&meta, &body.get("_held_suppressed"));
        }
    }

    #[func]
    pub(crate) fn held_code(&self, mut body: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFcLate.held_code");
        let code = object(&body, "arsenal")
            .and_then(|arsenal| crate::gs_weapon::net_pull::fitting_code(&arsenal))
            .unwrap_or(0);
        body.set("_held_code", &code.to_variant());
        code
    }

    #[func]
    fn hear_local_gear(&self, presentation: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.hear_local_gear");
        let Some(mut steps) = object(&presentation, "steps") else {
            return;
        };
        let local = presentation
            .get("_camera_player")
            .try_to::<Gd<Node3D>>()
            .map(|node| node.to_variant())
            .unwrap_or_default();
        steps.set("local_body", &local);
    }

    #[func]
    fn wear(&self, mut presentation: Gd<Object>, player: Variant) {
        crate::calls::hit("GSSimFcLate.wear");
        if let Some(player) = as_object(&player) {
            super::view::gear::update(&mut presentation, &player);
        }
    }

    #[func]
    fn gear_of(&self, mut presentation: Gd<Object>, player: Variant) -> Variant {
        let _entered = crate::stock::entered(&presentation, "gear_of");
        as_object(&player).map_or_else(Variant::nil, |player| {
            super::view::gear::kind(&mut presentation, &player).to_variant()
        })
    }

    #[func]
    fn apply_spawns(&self, layer: Gd<Object>, sites: Variant, map_id: GString) {
        crate::calls::hit("GSSimFcLate.apply_spawns");
        let mut layer = layer;
        let points = layer.call("table", &[map_id.to_variant(), "spawns".to_variant()]);
        if points
            .try_to::<AnyDictionary>()
            .is_ok_and(|points| !points.is_empty())
        {
            let on = Some(layer);
            let overrides = self.class(&on, "GSSpawnOverrides");
            call_static(&overrides, "apply", &[sites, points]);
        }
    }

    #[func]
    fn touch_on(&self, client: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFcLate.touch_on");
        object(&client, "_touch").is_some_and(|mut touch| touch.call("active", &[]).booleanize())
    }

    #[func]
    pub(crate) fn drop_sweepers(&self, mut game: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcLate.drop_sweepers");
        let out = game.get("_sweepers");
        out.clone().call("clear", &[]);
        let drops = object(&game, "drops");
        if let Some(drops) = drops.clone()
            && !super::drops::has_work(&drops)
        {
            return out;
        }
        let table = super::table(&game);
        let tick = game.get("_tick");
        let mut named = match drops {
            Some(drops) if !table.is_nil() => super::drops::takers_in(&drops, table, tick),
            _ => Variant::nil(),
        };
        if named.is_nil() {
            let mut ids = PackedInt64Array::new();
            if let Ok(all) = super::who::ids(&mut game).try_to::<AnyArray>() {
                for id in all.iter_shared() {
                    ids.push(int(&id));
                }
            }
            named = ids.to_variant();
        }
        if let Some(rows) = object(&game, "_sweeper_rows")
            .and_then(|r| r.try_cast::<crate::fc_near::GSSimFcSweepers>().ok())
            && let Ok(target) = out.try_to::<AnyDictionary>()
            && let Ok(players) = game.get("_players").try_to::<AnyDictionary>()
            && let Ok(ids) = named.try_to::<PackedInt64Array>()
        {
            rows.bind().fill(target, players, ids);
        }
        out
    }

    #[func]
    pub(crate) fn sweep_jail(&self, mut game: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.sweep_jail");
        if !game.get("is_authority").booleanize() {
            return;
        }
        let Some(jail) = path(&game, &["map", "jail"]) else {
            return;
        };
        if !jail.get("enabled").booleanize() {
            return;
        }
        let table = super::table(&game);
        let tick = game.get("_tick");
        let by = super::game::GSSimFcTickGame {}.sweep_jail(game.clone(), jail, table, int(&tick));
        if by < 0 {
            return;
        }
        let on = script_of(&game);
        let log = self.class(&on, "GSLog");
        let mut what = VarDictionary::new();
        what.set("by", by);
        what.set("tick", &tick);
        call_static(
            &log,
            "info",
            &[
                game.get("CHANNEL"),
                "the jail's gate opened".to_variant(),
                what.to_variant(),
            ],
        );
        game.emit_signal("jail_changed", &[]);
    }

    #[func]
    fn take_roof_layout(&self, mut client: Gd<Object>, layout: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.take_roof_layout");
        client.set("_roof_layout", &layout.to_variant());
        let mut layout = layout;
        let mut names = Array::<StringName>::new();
        names.push(&StringName::from("world"));
        let roof = layout.call("mask_of", &[names.to_variant()]);
        client.set("_roof_mask", &roof);
        let mut tagged = Array::<StringName>::new();
        tagged.push(&StringName::from("world"));
        tagged.push(&StringName::from("prop"));
        let tag = layout.call("mask_of", &[tagged.to_variant()]);
        client.set("_tag_mask", &tag);
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn add_hull_at(
        &self,
        game: Gd<Object>,
        out: Variant,
        i: i64,
        id: i64,
        me_at: Vector3,
        coarse: f64,
        known: bool,
        at: Vector3,
    ) {
        crate::calls::hit("GSSimFcLate.add_hull_at");
        let Some(hulls) = object(&game, "_hulls").and_then(|h| h.try_cast::<GSSimFcHulls>().ok())
        else {
            return;
        };
        let asked = PackedFloat64Array::from(
            [
                i as f64,
                if known { 1.0 } else { 0.0 },
                f64::from(at.x),
                f64::from(at.y),
                f64::from(at.z),
            ]
            .as_slice(),
        );
        let reach = float(&game.get("HULL_REACH_SQ"));
        let row = hulls.bind().row(game, asked, id, me_at, coarse, reach);
        if let Ok(mut out) = out.try_to::<VarArray>() {
            out.extend_array(&row);
        }
    }

    #[func]
    pub(super) fn solid_hulls(&self, game: Gd<Object>, id: i64, tick: i64) -> Variant {
        crate::calls::hit("GSSimFcLate.solid_hulls");
        let t_h = usec();
        let on = script_of(&game);
        let got = object(&game, "_hulls")
            .and_then(|h| h.try_cast::<GSSimFcHulls>().ok())
            .map(|hulls| {
                hulls.bind().solid(
                    game.clone(),
                    id,
                    tick,
                    float(&game.get("HULL_NEAR_SQ")),
                    float(&game.get("HULL_REACH_SQ")),
                    float(&game.get("TELEPORT_CUT")),
                    game.get("hull_near_on").booleanize(),
                )
            })
            .unwrap_or_default()
            .to_variant();
        let probe = self.class(&on, "FcFrameProbe");
        charge(probe, |clock| clock.add("p_hulls", t_h));
        got
    }

    #[func]
    pub(crate) fn crowd_close(&self, player: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.crowd_close");
        let Some(mut draw) = object(&player, "_crowd_draw") else {
            return;
        };
        #[cfg(feature = "remote_render")]
        let native = draw
            .clone()
            .try_cast::<crate::fc_client::crowd::GSSimFcCrowd>()
            .ok();
        #[cfg(feature = "remote_render")]
        let open = native.as_ref().is_some_and(|draw| draw.bind().is_open());
        #[cfg(not(feature = "remote_render"))]
        let open = draw.call("is_open", &[]).booleanize();
        if !open {
            return;
        }
        let gate = if player.get("anim_gate_enabled").booleanize() {
            1.0
        } else {
            0.0
        };
        let still = PackedFloat64Array::from(
            [
                gate,
                float(&player.get("anim_gate_every")),
                float(&player.get("still_anim_hz")),
                float(&player.get("STILL_AFTER_SEC")),
                float(&player.get("STILL_SPEED2")),
            ]
            .as_slice(),
        );
        #[cfg(feature = "remote_render")]
        if let Some(native) = native {
            crate::fc_client::crowd::GSSimFcCrowd::close(
                native,
                player.get("pose_skip_enabled").booleanize(),
                still,
            );
        }
        #[cfg(not(feature = "remote_render"))]
        draw.call(
            "close",
            &[player.get("pose_skip_enabled"), still.to_variant()],
        );
    }

    #[func]
    pub(crate) fn crowd_present(
        &self,
        mut player: Gd<Object>,
        bodies: Variant,
        delta: f64,
        eye: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimFcLate.crowd_present");
        if player.get("present_remote_paused").booleanize() {
            return false;
        }
        let count = bodies
            .try_to::<AnyArray>()
            .map(|bodies| bodies.len())
            .unwrap_or(0);
        let ids = player
            .get("_crowd_ids")
            .try_to::<PackedInt64Array>()
            .map(|ids| ids.len())
            .unwrap_or(0);
        if object(&player, "_crowd_lod").is_none()
            || ids != count
            || (object(&player, "_crowd_draw").is_none() && player.call("crowd_draw", &[]).is_nil())
        {
            return false;
        }
        let Some(mut draw) = object(&player, "_crowd_draw") else {
            return false;
        };
        let on = Some(player.clone());
        let rules = self.class(&on, "TagRules");
        let icons = self.class(&on, "FcWeaponIcons");
        let sprites = as_object(&constant(&icons, "shared"))
            .is_some_and(|shared| shared.get("sprites").booleanize());
        let net = self.class(&on, "AwWeaponNet");
        let value = |field: &str| float(&player.get(field));
        let gate = if player.get("anim_gate_enabled").booleanize() {
            1.0
        } else {
            0.0
        };
        let skip = if player.get("pose_skip_enabled").booleanize() {
            1.0
        } else {
            0.0
        };
        let lod = PackedFloat64Array::from(
            [
                value("lod_off_every"),
                value("LOD_OFF_DT"),
                value("LOD_FARTHEST_DT"),
                value("LOD_FAR_DT"),
                value("ANIM_GATE_OFF_DT"),
                value("ANIM_GATE_FAR_DT"),
                value("ANIM_GATE_DT"),
                gate,
            ]
            .as_slice(),
        );
        let still = PackedFloat64Array::from(
            [
                gate,
                value("anim_gate_every"),
                value("still_anim_hz"),
                value("STILL_AFTER_SEC"),
                value("STILL_SPEED2"),
            ]
            .as_slice(),
        );
        let held = PackedFloat64Array::from(
            [
                skip,
                value("HELD_RETELL"),
                float(&constant(&net, "FIRE_SEQ_WRAP")),
            ]
            .as_slice(),
        );
        #[cfg(feature = "remote_render")]
        {
            let Ok(native) = draw.try_cast::<crate::fc_client::crowd::GSSimFcCrowd>() else {
                return false;
            };
            let Ok(crowd_lod) = player
                .get("_crowd_lod")
                .try_to::<Gd<crate::present::GSSimPresentLod>>()
            else {
                return false;
            };
            let Ok(bodies) = bodies.try_to::<AnyArray>() else {
                return false;
            };
            crate::fc_client::crowd::GSSimFcCrowd::present(
                native,
                crowd_lod,
                bodies,
                delta,
                eye,
                int(&constant(&rules, "occluder_mask")) as u32,
                Time::singleton().get_ticks_msec() as i64,
                int(&player.get("OCCLUSION_RECHECK_MSEC")),
                lod,
                !sprites,
                still,
                held,
            );
        }
        #[cfg(not(feature = "remote_render"))]
        draw.call(
            "present",
            &[
                player.get("_crowd_lod"),
                bodies,
                delta.to_variant(),
                eye.to_variant(),
                constant(&rules, "occluder_mask"),
                (Time::singleton().get_ticks_msec() as i64).to_variant(),
                player.get("OCCLUSION_RECHECK_MSEC"),
                lod.to_variant(),
                (!sprites).to_variant(),
                still.to_variant(),
                held.to_variant(),
            ],
        );
        true
    }

    /// The batch's rows gathered and applied: what each player's tick reads before it runs.
    #[func]
    pub(crate) fn pc_fill(&self, mut game: Gd<Object>, mut fill: Gd<Object>) {
        crate::calls::hit("GSSimFcLate.pc_fill");
        let on = script_of(&game);
        let phases = self.class(&on, "FcNativePhases");
        let timing = constant(&phases, "timing").booleanize();
        let fine = game.get("_pc_fine").booleanize();
        let t_fill = if fine || timing { usec() } else { 0 };
        // An idle row skips its input in script.
        let rest = super::input::keys_rest(&game).to_variant();
        game.set("_pc_rest", &rest);
        let ids = game.get("_pc_ids");
        let tick = game.get("_tick");
        let players = game.get("_players");
        #[cfg(feature = "volumes")]
        let Ok(mut fill) = fill.try_cast::<crate::roster_fill::GSSimRosterFill>() else {
            return;
        };
        #[cfg(feature = "volumes")]
        let (gathered, rows) = {
            let (Ok(ids), Ok(pairs), Ok(input)) = (
                ids.try_to(),
                game.get("_batch_pairs").try_to(),
                game.get("_pc_input_fn").try_to(),
            ) else {
                return;
            };
            let mut fill = fill.bind_mut();
            let gathered = fill.heads(
                ids,
                pairs,
                Variant::nil(),
                input,
                rest.booleanize(),
                int(&tick),
            );
            (gathered, fill.rows().to_variant())
        };
        #[cfg(not(feature = "volumes"))]
        let (gathered, rows) = {
            let gathered = int(&fill.call(
                "heads",
                &[
                    ids.clone(),
                    game.get("_batch_pairs"),
                    Variant::nil(),
                    game.get("_pc_input_fn"),
                    rest,
                    tick.clone(),
                ],
            ));
            (gathered, fill.call("rows", &[]))
        };
        game.set("_batch_rows", &rows);
        if game.get("_pc_surfing").booleanize()
            && let Some(rides) = object(&game, "surf_rides")
            && let Some(native) = super::rides::native(&rides)
        {
            native
                .bind()
                .before_all(rides, ids.clone(), players.clone());
        }
        let Some(mut pre) = object(&game, "_volume_pre") else {
            return;
        };
        let mut usable = false;
        let mut volumes = Variant::nil();
        let marks = game.get("_pc_mark_due").booleanize() && gathered > 0;
        if marks {
            #[cfg(feature = "volumes")]
            let first = fill.bind().first().to_variant();
            #[cfg(not(feature = "volumes"))]
            let first = fill.call("first", &[]);
            let id = ids.call("get", &[first]);
            if let Some(first) = as_object(&players.call("get", &[id])) {
                let map = as_object(&first.get("_map"));
                usable = super::roster_passes::volumes_ready(&mut pre, map.as_ref());
            }
            if usable {
                volumes = super::roster_passes::volumes(&pre);
            }
            game.set("_pc_mark_due", &false.to_variant());
        }
        let mut player_class = self.class(&on, "FcPlayer");
        let unread = usable && volumes.is_nil();
        #[cfg(feature = "volumes")]
        let deltas = fill
            .bind_mut()
            .apply(
                int(&tick),
                float(&game.get("_pc_delta")),
                int(&constant(&player_class, "BODY_MAX_GAP")),
                volumes.try_to().ok(),
                super::vec3(&pre.get("BELOW")),
                super::vec3(&pre.get("ABOVE")),
                marks,
                unread,
            )
            .to_variant();
        #[cfg(not(feature = "volumes"))]
        let deltas = fill.call(
            "apply",
            &[
                tick,
                game.get("_pc_delta"),
                constant(&player_class, "BODY_MAX_GAP"),
                volumes,
                pre.get("BELOW"),
                pre.get("ABOVE"),
                marks.to_variant(),
                unread.to_variant(),
            ],
        );
        game.set("_pc_deltas", &deltas);
        if let Some(mut batch) = object(&game, "_ctl_batch") {
            batch.set("deltas", &deltas);
        }
        if timing
            && let (Some(mut phases), Ok(mut spent)) = (
                phases.clone(),
                constant(&phases, "native_us").try_to::<PackedInt64Array>(),
            )
        {
            let at = int(&phases.get("US_FILL")) as usize;
            if at < spent.len() {
                spent[at] += usec() - t_fill;
                phases.set("native_us", &spent.to_variant());
            }
        }
        let Ok(tallies) = fill.call("tallies", &[]).try_to::<PackedInt64Array>() else {
            return;
        };
        let idle = int(&game.get("keys_idle")) + tallies[0];
        game.set("keys_idle", &idle.to_variant());
        if let Some(player) = player_class.as_mut() {
            let skipped = int(&player.get("body_skipped")) + tallies[1];
            player.set("body_skipped", &skipped.to_variant());
        }
        if fine {
            let probe = self.class(&on, "FcFrameProbe");
            charge(probe, |clock| {
                clock.lap("pl_rows", t_fill);
            });
        }
    }

    /// The level's own sight for a spawn, `None` while a script overrides it or the trace is not one gs-sim holds.
    #[func]
    fn native_sight(&self, mut stack: Gd<Object>, tick: i64) -> Variant {
        crate::calls::hit("GSSimFcLate.native_sight");
        let Some(mut trace) = path(&stack, &["game", "combat", "trace"]) else {
            return Variant::nil();
        };
        let on = script_of(&stack);
        let flat_class = self.class(&on, "GSTraceFlat");
        let glass_class = self.class(&on, "FcGlassTrace");
        let script = script_of(&trace);
        let is_flat = script == flat_class && trace.call("is_native", &[]).booleanize();
        if !is_flat && script != glass_class {
            return Variant::nil();
        }
        if int(&stack.get("_sight_stock")) < 0 {
            let mut root = on.clone();
            while let Some(base) = root
                .clone()
                .and_then(|mut root| as_object(&root.call("get_base_script", &[])))
            {
                root = Some(base);
            }
            let hooks = self.class(&on, "GSNativeHooks");
            let overridden = call_static(
                &hooks,
                "overridden",
                &[
                    stack.to_variant(),
                    root.to_variant(),
                    stack.get("SIGHT_HOOKS"),
                    "spawn sight".to_variant(),
                ],
            )
            .booleanize();
            stack.set("_sight_stock", &i64::from(!overridden).to_variant());
        }
        if int(&stack.get("_sight_stock")) == 0 {
            return Variant::nil();
        }
        let eye = super::who::eye_height().to_variant();
        if !is_flat {
            return trace.call("spawn_sight", &[tick.to_variant(), eye]);
        }
        trace.call("prepare", &[]);
        if object(&stack, "_flat_sight").is_none() {
            let made = self.side_native(&on, "GSSimSpawnSight", "begin_flat");
            stack.set("_flat_sight", &made);
        }
        let bvh = trace.get("_bvh");
        match object(&stack, "_flat_sight") {
            Some(mut sight) if !bvh.is_nil() => {
                sight.call(
                    "begin_flat",
                    &[tick.to_variant(), bvh, trace.get("floor_y"), eye],
                );
                sight.to_variant()
            }
            _ => Variant::nil(),
        }
    }
}
