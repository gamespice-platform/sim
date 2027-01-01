//! The declaration order is the game's wire order. Each field keeps its audience,
//! prediction policy, interpolation and quantisation from the original layout.
use super::{Layout, Obj, Stock};
use godot::prelude::*;
static PLAYER: [Stock; 12] = [
    Stock::new(
        "airdrift_player_net.gd",
        &["_net_apply_input", "_net_simulate"],
    ),
    Stock::new(
        "playlot_player_net.gd",
        &["_net_apply_input", "_net_simulate"],
    ),
    Stock::new("ph_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("hs_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("mm_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("dr_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("lm_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("zz_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new(
        "hungry_piece_net.gd",
        &["_net_apply_input", "_net_simulate"],
    ),
    Stock::new("sc_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("bfh_player_net.gd", &["_net_apply_input", "_net_simulate"]),
    Stock::new("wo_player_net.gd", &["_net_apply_input", "_net_simulate"]),
];
static MATCH: Stock = Stock::new("hungry_match_net.gd", &[]);
impl Layout<'_> {
    fn work(&mut self, stock: &Stock) {
        let work = if stock.own(self.net) == 0 {
            self.net.get("_work")
        } else {
            Variant::nil()
        };
        self.net.set("net_work", &work);
    }
    fn boolean(&mut self, name: &str, owner: bool, server: bool) {
        self.field(name.into(), "BOOL", 0, false, owner, server, 0);
    }
    fn unsigned(&mut self, name: &str, bits: i64, owner: bool, server: bool) {
        self.field(name.into(), "UINT", bits, false, owner, server, 0);
    }
    fn range(&mut self, name: &str, bits: i64, limit: f64, owner: bool, server: bool) {
        if let Some(mut row) = self.field(name.into(), "FLOAT_RANGE", bits, false, owner, server, 0)
        {
            row.set("min_value", &0f64.to_variant());
            row.set("max_value", &limit.to_variant());
        }
    }
    fn movement(&mut self) {
        for (name, kind, bits, interpolate) in [
            ("net_position", "VECTOR3_POSITION", 0, true),
            ("net_velocity", "VECTOR3_VELOCITY", 0, false),
            ("net_yaw", "ANGLE", 12, true),
            ("net_pitch", "ANGLE", 9, true),
            ("net_crouch", "FLOAT_RANGE", 6, true),
            ("net_flags", "UINT", 64, false),
            ("net_modifiers", "UINT", 48, false),
        ] {
            if let Some(mut row) = self.field(name.into(), kind, bits, interpolate, false, false, 0)
                && name == "net_crouch"
            {
                row.set("min_value", &0f64.to_variant());
                row.set("max_value", &1f64.to_variant());
            }
        }
        self.unsigned("net_timers", 56, true, false);
    }
    fn weapons(&mut self) {
        for (name, bits, owner) in [
            ("net_slot", 5, false),
            ("net_magazine", 9, true),
            ("net_reserve", 11, true),
            ("net_fire_seq", 4, false),
            ("net_fire_kind", 3, false),
        ] {
            self.unsigned(name, bits, owner, false);
        }
        for name in ["net_reloading", "net_switching"] {
            self.field(name.into(), "BOOL", 1, false, false, false, 0);
        }
    }
    fn admin(&mut self, server: bool) {
        self.boolean("net_blind", true, server);
        self.boolean("net_beacon", false, server);
    }
    fn scoreboard(&mut self, server: bool, signed: bool) {
        if signed {
            self.field("net_points".into(), "VARINT", 0, false, false, server, 0);
        } else {
            self.unsigned("net_points", 16, false, server);
        }
        self.unsigned("net_ping", 10, false, true);
        self.boolean("net_watching", false, server);
    }
    fn airdrift(&mut self) {
        self.admin(false);
        self.unsigned("net_weapon", 4, true, false);
    }
    fn playlot(&mut self) {
        self.admin(true);
        self.boolean("net_creative", false, true);
        self.weapons();
        self.boolean("net_downed", false, true);
        self.boolean("net_flashlight", false, true);
        self.unsigned("net_multi", 11, false, true);
    }
    fn hide(&mut self, seek: bool) {
        self.range("net_health", 12, 1000., false, seek);
        self.range("net_max_health", 14, 1000., false, seek);
        self.scoreboard(seek, false);
        self.range("net_taunt_meter", 7, 1., true, seek);
        if seek {
            self.range("net_sight_meter", 7, 1., true, true);
            self.boolean("net_held", true, true);
            self.boolean("net_caught", false, true);
        } else {
            self.unsigned("net_reveal_wait", 10, true, false);
            self.weapons();
        }
        self.admin(seek);
        self.boolean("net_marked", false, seek);
        self.boolean("net_flashlight", false, seek);
        self.unsigned("net_warp", 4, false, seek);
    }
    fn murder(&mut self) {
        self.range("net_health", 12, 1000., false, false);
        self.range("net_max_health", 14, 1000., false, false);
        self.scoreboard(false, true);
        self.unsigned("net_armed", 2, false, false);
        self.unsigned("net_blood", 3, false, false);
        self.boolean("net_flashlight", false, false);
        self.unsigned("net_shirt", 4, false, false);
        self.unsigned("net_attacks", 4, false, false);
        self.range("net_ready_in", 8, 30., true, false);
        self.boolean("net_held", true, false);
        self.boolean("net_beacon", false, false);
        self.unsigned("net_warp", 4, false, false);
    }
    fn deathrun(&mut self) {
        self.range("net_health", 12, 1000., false, true);
        self.boolean("net_finished", false, true);
        self.unsigned("net_points", 16, false, true);
        self.unsigned("net_ping", 10, false, true);
        self.boolean("net_at_end", false, true);
        self.boolean("net_watching", false, true);
        self.weapons();
        self.admin(true);
        self.boolean("net_flashlight", false, false);
        self.unsigned("net_warp", 4, false, true);
    }
    fn look(&mut self) {
        self.unsigned("net_level", 7, false, false);
        self.boolean("net_flashlight", false, false);
        self.boolean("net_won", false, false);
        self.range("net_meter", 8, 1., true, false);
        self.boolean("net_caught", true, false);
        self.unsigned("net_warp", 4, false, false);
    }
    fn zombie(&mut self) {
        self.unsigned("net_stamina", 28, true, false);
        self.range("net_health", 14, 2000., false, true);
        self.range("net_max_health", 12, 2000., false, true);
        self.unsigned("net_life", 2, false, true);
        self.unsigned("net_incaps", 4, false, true);
        self.range("net_temp", 10, 400., false, true);
        self.unsigned("net_pin", 3, false, true);
        self.range("net_use", 7, 1., false, true);
        self.range("net_helped", 7, 1., false, true);
        self.unsigned("net_using", 4, false, true);
        for name in ["net_kits", "net_pills", "net_defibs"] {
            self.field(name.into(), "VARINT", 0, false, false, true, 0);
        }
        for (name, bits) in [
            ("net_status", 8),
            ("net_stun", 6),
            ("net_flash", 5),
            ("net_carry", 10),
        ] {
            self.unsigned(name, bits, false, true);
        }
        self.scoreboard(true, true);
        self.weapons();
        self.unsigned("net_fire_mode", 2, true, false);
        self.unsigned("net_fitted", 32, false, false);
        self.admin(true);
        self.boolean("net_flashlight", false, true);
        self.unsigned("net_warp", 4, false, true);
    }
    fn transport_seat(&mut self, bus: bool) {
        self.range("net_health", 12, 1000., false, true);
        self.boolean("net_riding", false, true);
        if !bus {
            self.weapons();
        }
        self.admin(true);
        self.boolean("net_flashlight", false, bus);
        if bus {
            self.field("net_bus".into(), "VARINT", 0, false, false, true, 0);
            self.unsigned("net_watch", 3, true, true);
            self.field("net_watch_target".into(), "VARINT", 0, false, true, true, 0);
            // The bus may not have spawned when `net_bus` arrives, so it is looked up each snapshot.
            self.net
                .clone()
                .set("state_applied_every_snapshot", &true.to_variant());
        } else {
            self.unsigned("net_warp", 4, false, true);
        }
    }
    fn wipeout(&mut self) {
        self.range("net_health", 12, 1000., false, false);
        self.unsigned("net_checkpoint", 6, false, false);
        self.boolean("net_finished", false, false);
        self.scoreboard(false, false);
        self.boolean("net_carrying", false, false);
        self.weapons();
        self.admin(false);
        self.boolean("net_flashlight", false, false);
        self.unsigned("net_warp", 4, false, false);
    }
    fn piece(&mut self) {
        let Some(sync) = super::obj(self.net, "_planar") else {
            return;
        };
        for (name, write, read, position) in [
            ("net_position", "write_position", "read_position", true),
            ("net_velocity", "write_velocity", "read_velocity", false),
        ] {
            if let Some(mut row) = self.field(name.into(), "CUSTOM", 0, position, false, false, 0) {
                row.set(
                    "write_fn",
                    &Callable::from_object_method(&sync, write).to_variant(),
                );
                row.set(
                    "read_fn",
                    &Callable::from_object_method(&sync, read).to_variant(),
                );
                if position {
                    row.set("priority", &4f64.to_variant());
                }
            }
        }
        self.field("net_mass".into(), "UINT", 20, true, false, false, 0);
        self.unsigned("net_flags", 16, false, true);
        self.unsigned("net_admin", 8, false, false);
        self.admin(true);
    }
    fn match_state(&mut self) {
        for (name, bits) in [
            ("net_state", 3),
            ("net_round", 6),
            ("net_ends_at", 32),
            ("net_winner", 6),
            ("net_frozen", 1),
        ] {
            if let Some(mut row) = self.field(name.into(), "UINT", bits, false, false, true, 0) {
                row.set("priority", &8f64.to_variant());
            }
        }
    }
}
pub(super) fn register(behaviour: &mut Obj) -> bool {
    static WALKER: Stock = Stock::new("dd_walker_net.gd", &[]);
    if WALKER.extends(behaviour) {
        let mut layout = Layout::new(behaviour);
        layout.mirror(WALKER.file(), "walker");
        layout.field(
            "net_position".into(),
            "VECTOR3_POSITION",
            0,
            true,
            false,
            true,
            0,
        );
        layout.field("net_yaw".into(), "ANGLE", 10, true, false, true, 0);
        return true;
    }
    if MATCH.extends(behaviour) {
        Layout::new(behaviour).match_state();
        return true;
    }
    let Some(stock) = PLAYER.iter().find(|stock| stock.extends(behaviour)) else {
        return false;
    };
    let mut layout = Layout::new(behaviour);
    layout.work(stock);
    if stock.file() == "hungry_piece_net.gd" {
        layout.piece();
        return true;
    }
    layout.movement();
    match stock.file() {
        "airdrift_player_net.gd" => layout.airdrift(),
        "playlot_player_net.gd" => layout.playlot(),
        "ph_player_net.gd" => layout.hide(false),
        "hs_player_net.gd" => layout.hide(true),
        "mm_player_net.gd" => layout.murder(),
        "dr_player_net.gd" => layout.deathrun(),
        "lm_player_net.gd" => layout.look(),
        "zz_player_net.gd" => layout.zombie(),
        "sc_player_net.gd" => layout.transport_seat(false),
        "bfh_player_net.gd" => layout.transport_seat(true),
        "wo_player_net.gd" => layout.wipeout(),
        _ => {}
    }
    true
}
