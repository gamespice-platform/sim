//! The killcam's frame for Fatal Contact's local player (`GSSimFcSpectator.killcam`): the pieces it hides while it
//! plays, the body record or re-pose, the camera fade at the replay's lens, the HUD left hidden with no screen up and
//! the solo match's end.

use crate::fc_tick::who;
use crate::roster_tick::{field, put};
use godot::classes::{Camera3D, Node, ResourceLoader, Time};
use godot::prelude::*;

crate::killview_roster::names! {
    game, player, hud, view_model, killcam, killview, winner_reveal, camera, killcam_shots, _offline, _reveal_hid,
    _killview_eye_killer, _keep_killview_killer_hidden, _begin_match_end, hide_while_playing,
    world_mask, crowd_players, crowd_hz, record_hz, _again, now_fn, record, frame, repose, pose, set_replay_on_screen, is_active,
    is_playing, visible, match_node, state, update,
}

type Script = Gd<Object>;

fn yes(of: &Script, name: &StringName) -> bool {
    of.clone().call(name, &[]).try_to_relaxed().unwrap_or(false)
}

fn load(path: &str) -> Option<Script> {
    ResourceLoader::singleton()
        .load(path)
        .map(|r| r.upcast::<Object>())
}

/// What the killcam's frame keeps between frames.
#[derive(Default)]
pub(crate) struct Killcam {
    recorded_usec: i64,
    seen_match_state: Option<i64>,
    bodies_rate: Option<Script>,
    player_class: Option<Script>,
    names: Option<std::rc::Rc<Names>>,
}

/// The camera a kill view or final killcam draws through; `None` when neither plays.
pub(crate) fn replay_lens(client: &Script) -> Option<Gd<Camera3D>> {
    static CLIENT: crate::stock::Stock =
        crate::stock::Stock::new("fc_client_hud_and_camera.gd", &["_replay_lens"]);
    if CLIENT.own(client) != 0 {
        return client.clone().call("_replay_lens", &[]).try_to().ok();
    }
    ["killview", "killcam"]
        .iter()
        .filter_map(|key| crate::game_frame::obj(client, key))
        .filter_map(|view| crate::game_frame::obj(&view, "camera"))
        .filter_map(|cam| cam.try_cast::<Camera3D>().ok())
        .find(|cam| cam.is_current())
}

impl Killcam {
    fn names(&mut self) -> std::rc::Rc<Names> {
        self.names
            .get_or_insert_with(|| std::rc::Rc::new(Names::new()))
            .clone()
    }

    pub(crate) fn frame(&mut self, client: &Gd<Node>, match_end: i64) {
        let k = self.names();
        let mut me: Script = client.clone().upcast();
        let Some(mut killcam) = field::<Script>(&me, &k.killcam) else {
            return;
        };
        let Some(mut game) = field::<Script>(&me, &k.game) else {
            return;
        };

        // A new array only when the pieces change.
        let (hud, view_model) = (me.get(&k.hud), me.get(&k.view_model));
        let hidden: VarArray = field(&killcam, &k.hide_while_playing).unwrap_or_default();
        if hidden.len() != 2 || hidden.at(0) != hud || hidden.at(1) != view_model {
            put(
                &mut killcam,
                &k.hide_while_playing,
                varray![&hud, &view_model],
            );
        }
        let mask = who::level_mask(&me);
        killcam.set(&k.world_mask, &mask);

        let now = Time::singleton().get_ticks_usec() as i64;
        let bodies = who::players(&mut game);
        let count = bodies.try_to::<VarArray>().map_or(0, |a| a.len()) as i64;
        if self.bodies_rate.is_none() {
            self.bodies_rate = load("res://game/fc_killcam_bodies.gd");
        }
        let hz = self.bodies_rate.as_ref().map_or(0.0, |s| {
            let crowd = field::<i64>(s, &k.crowd_players).unwrap_or(0);
            let hz = if crowd > 0 && count > crowd {
                &k.crowd_hz
            } else {
                &k.record_hz
            };
            field::<f64>(s, hz).unwrap_or(0.0)
        });
        let gap = if hz > 0.0 { (1.0e6 / hz) as i64 } else { 0 };
        let playing = crate::killcam_clock::client::host::playing(&killcam);
        let again: VarArray = field(&killcam, &k._again).unwrap_or_default();
        if gap == 0 || playing || now - self.recorded_usec >= gap {
            self.recorded_usec = now;
            if let Some(mut shots) = field::<Script>(&me, &k.killcam_shots)
                && !playing
                && let Some(clock) = field::<Callable>(&killcam, &k.now_fn)
            {
                let at = clock.call(&[]);
                if let Ok(mut log) = shots
                    .get("_log")
                    .try_to::<Gd<crate::fc_server::killcam_log::GSSimFcKillcamLog>>()
                    && let Ok(players) = bodies.try_to::<godot::builtin::AnyArray>()
                {
                    log.bind_mut().record(at.to::<f64>(), players);
                } else {
                    shots.call(&k.record, &[at, bodies.clone()]);
                }
            }
            crate::killcam_clock::client::host::frame(&mut killcam);
        } else if !again.is_empty() {
            crate::killcam_clock::client::host::repose(&mut killcam);
        }

        self.fade(client, client.get_process_delta_time());
        if self.player_class.is_none() {
            self.player_class = load("res://game/fc_player.gd");
        }
        let replaying = replay_lens(&me).is_some();
        if let Some(players) = self.player_class.as_mut() {
            if replaying
                && !players.get("replay_on_screen").booleanize()
                && let Ok(bodies) = bodies.try_to::<VarArray>()
            {
                for body in bodies.iter_shared() {
                    if let Ok(player) = body.try_to::<Script>()
                        && let Some(mut bubble) =
                            crate::game_frame::obj(&player, "protection_bubble")
                    {
                        bubble.call("sync", vslice![false]);
                    }
                }
            }
            players.set("replay_on_screen", &replaying.to_variant());
        }
        self.restore_hud(client);

        let state = field::<Script>(&game, &k.match_node)
            .and_then(|m| field::<i64>(&m, &k.state))
            .unwrap_or(-1);
        let ended = state == match_end && self.seen_match_state != Some(state);
        if ended && field::<bool>(&me, &k._offline).unwrap_or(false) {
            me.call(&k._begin_match_end, &[]);
        }
        self.seen_match_state = Some(state);
    }

    /// The camera fade follows the camera on screen. It hangs off the player's camera, which a dead player's death
    /// camera keeps moving while a replay plays, so during one it focuses on the replay's own lens instead: the near
    /// test only, at once (an eased fade left a torso solid for a frame). Called after the replay posed the bodies.
    pub(crate) fn fade(&mut self, client: &Gd<Node>, delta: f64) {
        let k = self.names();
        let mut me: Script = client.clone().upcast();
        if field::<Script>(&me, &k._killview_eye_killer).is_some() {
            crate::fc_client::recoil::GSSimFcRecoil::keep_killer(me.clone());
        }
        let Some(mut fade) = field::<Script>(&me, &k.player)
            .and_then(|p| field::<Gd<Node>>(&p, &k.camera))
            .and_then(|c| c.get_node_or_null("Fade"))
        else {
            return;
        };
        let Some(lens) = replay_lens(&me) else {
            if !fade.is_processing() {
                fade.set_process(true);
            }
            return;
        };
        fade.set_process(false);
        let at = lens.get_global_position().to_variant();
        fade.call(&k.update, &[at.clone(), at, delta.max(1.0).to_variant()]);
    }

    /// Overlapping screens that each restore "what they found" left the HUD hidden for good.
    pub(crate) fn restore_hud(&mut self, client: &Gd<Node>) {
        let k = self.names();
        let me: Script = client.clone().upcast();
        let Some(mut hud) = field::<Script>(&me, &k.hud) else {
            return;
        };
        if field::<bool>(&hud, &k.visible).unwrap_or(true)
            || field::<VarDictionary>(&me, &k._reveal_hid).is_some_and(|d| !d.is_empty())
            || field::<Script>(&me, &k.killcam)
                .is_some_and(|o| crate::killcam_clock::client::host::playing(&o))
            || crate::fc_tick::path(&me, &["killview", "kv", "killcam"])
                .is_some_and(|c| c.get("state").to::<i64>() != 0)
            || field::<Script>(&me, &k.winner_reveal).is_some_and(|o| yes(&o, &k.is_active))
        {
            return;
        }
        godot_warn!("HUD was left hidden with no screen up; restored");
        put(&mut hud, &k.visible, true);
    }
}
