//! The client's rules a developer's own client script may replace: a script other than the game's `fc_client.gd` is
//! asked by name, the game's own is answered here.

use godot::classes::input::MouseMode;
use godot::classes::{Input, InputMap, Script as GdScriptRes};
use godot::prelude::*;

use super::{Inner, Script, ask, number, tell, yes};
use crate::names::{alive, read, read_dict};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;

static EXTRAS: Stock = Stock::new("fc_client_extras.gd", &["update_speakers"]);

pub(super) fn update_speakers(mut extras: Script) {
    if EXTRAS.own(&extras) != 0 || !EXTRAS.extends(&extras) {
        extras.call("update_speakers", &[]);
        return;
    }
    let (Ok(voice), Ok(game)) = (
        extras.get("voice").try_to::<Script>(),
        extras.get("game").try_to::<Script>(),
    ) else {
        return;
    };
    if voice.get("positional_playback").booleanize()
        && let Ok(players) = game.get("_players").try_to::<AnyDictionary>()
    {
        crate::fc_near::GSSimFcRows {}.place_speakers(voice, players);
    }
}

/// The settings' order of `own_body` (`FcClientVars.OWN_BODY_CHOICES`), after "auto".
const BODY_CHOICES: [&str; 4] = ["auto", "off", "legs", "body"];
/// `GSPlayerViewRules`: no own body, and the legs alone.
const BODY_OFF: i64 = 0;
const BODY_LEGS: i64 = 1;

impl Inner {
    /// Whether `client` runs the game's own script, so its rules are the ones below.
    pub(super) fn plain(&self, client: &Script) -> bool {
        if let Some(plain) = self.plain.get() {
            return plain;
        }
        let plain = client.get_script().is_some_and(|s| {
            s.upcast::<GdScriptRes>()
                .get_path()
                .to_string()
                .ends_with("/fc_client.gd")
        });
        self.plain.set(Some(plain));
        plain
    }

    pub(super) fn roaming(&self, client: &Script) -> bool {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.is_roaming, &[]).unwrap_or(false);
        }
        let (Some(game), Some(player)) = (
            alive::<Object>(client, &k.game),
            alive::<Object>(client, &k.player),
        ) else {
            return false;
        };
        let Some(spectate) = alive::<Object>(&game, &k.spectate) else {
            return false;
        };
        let player_id = read::<i64>(&player, &k.player_id);
        let id = if client.get("_roam_id").try_to::<i64>().ok() == Some(player_id) {
            client
                .get("_roam_key")
                .try_to_relaxed::<GString>()
                .unwrap_or_default()
        } else {
            let id = GString::from(&player_id.to_string());
            let mut client = client.clone();
            client.set("_roam_id", &player_id.to_variant());
            client.set("_roam_key", &id.to_variant());
            id
        };
        crate::spectate_camera::host::roaming(&spectate, &id)
    }

    pub(super) fn drives_view(&self, client: &Script) -> bool {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.mouse_drives_view, &[]).unwrap_or(false);
        }
        let forced = client.get(&k.mouse_capture_override);
        if forced.is_nil() {
            Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
        } else {
            forced.booleanize()
        }
    }

    pub(super) fn mouse_aims(&self, client: &Script) -> bool {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.right_mouse_aims, &[]).unwrap_or(true);
        }
        let settings =
            alive::<Object>(client, &k.presentation).and_then(|p| alive::<Object>(&p, &k.settings));
        settings.is_none_or(|s| crate::settings::value(&s, &k.right_mouse_aims).booleanize())
    }

    pub(super) fn props(&self, client: &Script) -> bool {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.props_on_e, &[]).unwrap_or(false);
        }
        alive::<Object>(client, &k.game)
            .and_then(|game| shown_mode(self, &game))
            .is_some_and(|mode| mode.get(&k.player_props).booleanize())
    }

    pub(super) fn touch_on(&self, client: &Script) -> bool {
        let k = &*self.k;
        match alive::<Object>(client, &k._port_touch).filter(|_| self.plain(client)) {
            Some(port) => ask(&port, &StringName::from("touch_on"), &[client.to_variant()]),
            None => ask(client, &k._touch_on, &[]),
        }
        .unwrap_or(false)
    }

    pub(super) fn camera_at(&self, client: &Script) -> Vector3 {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.camera_position, &[]).unwrap_or(Vector3::ZERO);
        }
        self.eye_camera(client)
            .map_or(Vector3::ZERO, |c| c.get_global_position())
    }

    /// The local player's own camera.
    pub(super) fn eye_camera(&self, client: &Script) -> Option<Gd<Node3D>> {
        let player = alive::<Object>(client, &self.k.player)?;
        alive::<Node3D>(&player, &self.k.camera)
    }

    /// Whether the dash key is down.
    pub(super) fn dash_held(&self) -> bool {
        let dash = &self.parts.dash;
        InputMap::singleton().has_action(dash) && Input::singleton().is_action_pressed(dash)
    }

    /// Which of the player's own body is drawn: their setting, else the server's `mp_fp_body`.
    pub(super) fn body_mode(&self, client: &Script) -> i64 {
        let k = &*self.k;
        if !self.plain(client) {
            return ask(client, &k.own_body_mode, &[]).unwrap_or(BODY_OFF);
        }
        let settings =
            alive::<Object>(client, &k.presentation).and_then(|p| alive::<Object>(&p, &k.settings));
        let mut picked = "auto".to_string();
        if let Some(settings) = settings {
            let key = StringName::from(&self.parts.own_body_key.stringify());
            if !crate::settings::read(
                &settings,
                &key,
                self.parts.own_body_default.clone(),
                "get_bool",
            )
            .booleanize()
            {
                return BODY_OFF;
            }
            picked = crate::settings::read(
                &settings,
                &k.first_person_body,
                "auto".to_variant(),
                "get_string",
            )
            .to_string();
        }
        let Some(game) = alive::<Object>(client, &k.game) else {
            return BODY_OFF;
        };
        let choice = BODY_CHOICES
            .iter()
            .position(|c| *c == picked)
            .map_or(-1, |at| at as i64);
        let mode = alive::<Object>(&game, &k.view_rules)
            .map(|r| {
                static VIEW: Stock = Stock::new("gs_player_view_rules.gd", &["own_body"]);
                if !VIEW.extends(&r) || VIEW.own(&r) != 0 {
                    return ask::<i64>(&r, &k.own_body, &[(choice - 1).to_variant()])
                        .unwrap_or(BODY_OFF);
                }
                if choice > 0 {
                    (choice - 1).clamp(0, 2)
                } else {
                    r.get("first_person_body").to::<i64>()
                }
            })
            .unwrap_or(BODY_OFF);
        let legs = mode == BODY_OFF
            && picked == "auto"
            && read_dict(&game, &k.movement_rules)
                .get(&k.fp_body)
                .is_some_and(|v| number(&v) != 0.0);
        if legs { BODY_LEGS } else { mode }
    }

    /// Reads the fire keys into the tick's weapon command.
    pub(super) fn read_fire(&self, client: &Script, command: &Script, driven: bool, roaming: bool) {
        let k = &*self.k;
        if !self.plain(client) {
            tell(
                client,
                &k._read_fire,
                &[command.to_variant(), driven.to_variant()],
            );
            return;
        }
        let Some(keys) = alive::<super::super::fire_keys::GSSimFcFireKeys>(client, &k._fire_keys)
        else {
            return;
        };
        let thrown = self.thrown_slot();
        keys.bind().read(
            client.clone(),
            command.clone(),
            driven,
            self.mouse_aims(client),
            self.props(client),
            roaming,
            thrown,
        );
    }

    pub(super) fn thrown_slot(&self) -> i64 {
        let ids = &self.parts.weapon_ids;
        let key = if ids.get("_thrown_before_heavy").booleanize() {
            "SLOT_HEAVY"
        } else {
            "SLOT_THROWN"
        };
        ids.get(key).try_to().unwrap_or_default()
    }

    /// Whether the replay's or the killcam's view is on.
    pub(super) fn watching_a_kill(&self, client: &Script) -> bool {
        let k = &*self.k;
        alive::<Object>(client, &k.killview)
            .is_some_and(|v| ask(&v, &k.is_active, &[]).unwrap_or(false))
            || alive::<Object>(client, &k.killcam)
                .is_some_and(|c| ask(&c, &k.is_playing, &[]).unwrap_or(false))
    }

    pub(super) fn living(&self, player: &Script) -> bool {
        crate::fc_tick::who::living(&mut player.clone())
    }

    pub(super) fn offline(&self, client: &Script) -> bool {
        yes(client, &self.k._offline)
    }
}

/// The mode the scoreboard and the bodies go by (`FcGame.displayed_mode`).
pub(super) fn shown_mode(inner: &Inner, game: &Script) -> Option<Script> {
    alive::<Object>(game, &inner.k.shown_mode).or_else(|| alive::<Object>(game, &inner.k.mode))
}
