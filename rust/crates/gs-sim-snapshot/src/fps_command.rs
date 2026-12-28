//! A shooter command's own fields as they go on the wire: game-fatal-contact's
//! `FcNetCommand._write` over `GSFpsCommand.write`, bit for bit. A resent copy is the packed body
//! ([`crate::input_batch`]), so a command is packed once per call that hands it over.

use crate::Writer;

/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;
/// `GSWeaponCommand.BUTTON_BITS`.
const FIRE_BITS: i64 = 13;
/// `FcNetCommand.AIM_BITS`: yaw and pitch again on a firing command.
const AIM_BITS: i64 = 16;
/// Bits of the weapon index for a row that names none (`FcContent.WEAPON_INDEX_BITS`).
const WEAPON_BITS: i64 = 8;
const VIEW_LAG_BITS: i64 = 10;
const VIEW_BACK_BITS: i64 = 7;
const VIEW_SPAN_BITS: i64 = 5;

/// The reticle offset's range, degrees either way, and its bits an axis (`FcNetCommand.RETICLE_MAX`, `RETICLE_BITS`).
pub const RETICLE_MAX: f64 = 3.0;
const RETICLE_BITS: i64 = 10;

/// Numbers [`FpsCommand::from_row`] reads; one more, when given, is [`FpsCommand::weapon_bits`], and two after that
/// [`FpsCommand::reticle`].
pub const ROW: usize = 14;
/// Whole numbers a view target takes in the flat list: id, back, span, eased, x, y, z.
pub const TARGET: usize = 7;

/// One tick of a player's intent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FpsCommand {
    pub tick: i64,
    pub delta: f64,
    pub strafe: f64,
    pub forward: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub move_buttons: i64,
    pub slot: i64,
    pub fire_buttons: i64,
    pub weapon: i64,
    /// Quarter ticks, -1 for none.
    pub view_lag_q: i64,
    /// Ticks, -1 for none.
    pub view_back: i64,
    pub view_span: i64,
    /// Send the lag on a command with no button down too.
    pub lag_always: bool,
    /// Bits the weapon index takes on the wire, the game's own width.
    pub weapon_bits: i64,
    /// Where the sights point off the view, (pitch, yaw) degrees. Some: a firing command carries a flag, and the two
    /// when either is not zero.
    pub reticle: Option<[f64; 2]>,
}

impl FpsCommand {
    /// The fields in declaration order, the last two optional; none for a row of another length.
    pub fn from_row(row: &[f64]) -> Option<Self> {
        let bits = |bits: f64| (bits as i64).clamp(1, 32);
        let (row, weapon_bits, reticle) = match row.split_at_checked(ROW)? {
            (row, []) => (row, WEAPON_BITS, None),
            (row, &[b]) => (row, bits(b), None),
            (row, &[b, pitch, yaw]) => (row, bits(b), Some([pitch, yaw])),
            _ => return None,
        };
        let &[
            tick,
            delta,
            strafe,
            forward,
            yaw,
            pitch,
            move_buttons,
            slot,
            fire_buttons,
            weapon,
            view_lag_q,
            view_back,
            view_span,
            lag_always,
        ] = row
        else {
            return None;
        };
        Some(Self {
            tick: tick as i64,
            delta,
            strafe,
            forward,
            yaw,
            pitch,
            move_buttons: move_buttons as i64,
            slot: slot as i64,
            fire_buttons: fire_buttons as i64,
            weapon: weapon as i64,
            view_lag_q: view_lag_q as i64,
            view_back: view_back as i64,
            view_span: view_span as i64,
            lag_always: lag_always != 0.0,
            weapon_bits,
            reticle,
        })
    }

    /// The trigger is down.
    pub fn attack(&self) -> bool {
        self.fire_buttons & ATTACK != 0
    }

    /// Writes the command; `targets` is [`TARGET`] numbers per view target, sent on a firing one.
    pub fn write(&self, w: &mut Writer, targets: &[i64]) {
        w.write_float_range(self.strafe, -1.0, 1.0, 10);
        w.write_float_range(self.forward, -1.0, 1.0, 10);
        w.write_angle(self.yaw, 12);
        w.write_float_range(self.pitch, -90.0, 90.0, 9);
        w.write_bits(self.move_buttons, 8);
        w.write_bits(self.slot.clamp(0, 15), 4);
        w.write_bits(self.fire_buttons, FIRE_BITS);
        if self.attack() {
            w.write_angle(self.yaw, AIM_BITS);
            w.write_float_range(self.pitch, -90.0, 90.0, AIM_BITS);
            write_clamped(w, self.weapon, self.weapon_bits);
            if let Some(reticle) = self.reticle {
                let off = reticle != [0.0, 0.0];
                write_bool(w, off);
                if off {
                    for axis in reticle {
                        w.write_float_range(axis, -RETICLE_MAX, RETICLE_MAX, RETICLE_BITS);
                    }
                }
            }
        }
        let lagged = (self.fire_buttons != 0 || self.lag_always) && self.view_lag_q >= 0;
        write_bool(w, lagged);
        if !lagged {
            return;
        }
        write_clamped(w, self.view_lag_q, VIEW_LAG_BITS);
        write_bool(w, self.view_back >= 0);
        if self.view_back >= 0 {
            write_clamped(w, self.view_back, VIEW_BACK_BITS);
            write_clamped(w, self.view_span, VIEW_SPAN_BITS);
        }
        let (targets, _) = targets.as_chunks::<TARGET>();
        let targeted = self.attack() && !targets.is_empty();
        write_bool(w, targeted);
        if !targeted {
            return;
        }
        w.write_varint(targets.len() as i64 - 1);
        for target in targets {
            for &field in &target[..3] {
                w.write_varint(field.max(0));
            }
            let eased = target[3] != 0;
            write_bool(w, eased);
            if eased {
                for &axis in &target[4..] {
                    w.write_svarint(axis);
                }
            }
        }
    }
}

fn write_bool(w: &mut Writer, value: bool) {
    w.write_bits(value as i64, 1);
}

fn write_clamped(w: &mut Writer, value: i64, bits: i64) {
    w.write_bits(value.clamp(0, (1 << bits) - 1), bits);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;

    fn row() -> [f64; ROW] {
        [
            500.0,
            1.0 / 64.0,
            1.0,
            -1.0,
            90.0,
            -45.0,
            5.0,
            2.0,
            0.0,
            9.0,
            13.0,
            4.0,
            2.0,
            0.0,
        ]
    }

    fn written(command: &FpsCommand, targets: &[i64]) -> Writer {
        let mut w = Writer::new();
        command.write(&mut w, targets);
        w
    }

    #[test]
    fn a_firing_command_carries_the_reticle_after_the_weapon() {
        let mut firing = row();
        firing[8] = 1.0;
        firing[10] = -1.0;
        let plain = written(&FpsCommand::from_row(&firing).unwrap(), &[]).bit_length();
        let with = |pitch: f64, yaw: f64| {
            let mut long = firing.to_vec();
            long.extend([8.0, pitch, yaw]);
            written(&FpsCommand::from_row(&long).unwrap(), &[])
        };
        assert_eq!(with(0.0, 0.0).bit_length(), plain + 1);
        let w = with(1.5, -2.0);
        assert_eq!(w.bit_length(), plain + 21);
        let mut r = Reader::new(&w.bytes);
        r.read_bits(10);
        r.read_bits(10);
        r.read_angle(12);
        r.read_float_range(-90.0, 90.0, 9);
        r.read_bits(8);
        r.read_bits(4);
        r.read_bits(13);
        r.read_angle(16);
        r.read_float_range(-90.0, 90.0, 16);
        r.read_bits(8);
        assert_eq!(r.read_bits(1), 1);
        assert!((r.read_float_range(-3.0, 3.0, 10) - 1.5).abs() < 0.01);
        assert!((r.read_float_range(-3.0, 3.0, 10) + 2.0).abs() < 0.01);
    }

    #[test]
    fn an_idle_command_is_the_movement_the_buttons_and_one_bit() {
        let command = FpsCommand::from_row(&row()).unwrap();
        let w = written(&command, &[7, 1, 2, 0, 0, 0, 0]);
        // `FcNetCommand.estimated_bits`: 49 of movement, 4 + 13 + 1.
        assert_eq!(w.bit_length(), 67);
        let mut r = Reader::new(&w.bytes);
        assert_eq!(r.read_bits(10), 1023);
        assert_eq!(r.read_bits(10), 0);
        assert!((r.read_angle(12) - 90.0).abs() < 0.05);
        assert!((r.read_float_range(-90.0, 90.0, 9) + 45.0).abs() < 0.2);
        assert_eq!(r.read_bits(8), 5);
        assert_eq!(r.read_bits(4), 2);
        assert_eq!(r.read_bits(13), 0);
        assert_eq!(r.read_bits(1), 0);
    }

    #[test]
    fn a_firing_command_carries_aim_weapon_lag_and_targets() {
        let mut row = row();
        row[8] = 1.0;
        // Past 64: the field is as wide as the game's own index.
        row[9] = 200.0;
        let command = FpsCommand::from_row(&row).unwrap();
        let w = written(&command, &[7, 1, 2, 0, 0, 0, 0, 300, 9, 8, 1, -5, 6, 0]);
        let mut r = Reader::new(&w.bytes);
        r.read_bits(49 + 4);
        assert_eq!(r.read_bits(13), 1);
        assert!((r.read_angle(16) - 90.0).abs() < 0.003);
        assert!((r.read_float_range(-90.0, 90.0, 16) + 45.0).abs() < 0.002);
        assert_eq!(r.read_bits(8), 200);
        assert_eq!(r.read_bits(1), 1);
        assert_eq!(r.read_bits(10), 13);
        assert_eq!(r.read_bits(1), 1);
        assert_eq!((r.read_bits(7), r.read_bits(5)), (4, 2));
        assert_eq!(r.read_bits(1), 1);
        assert_eq!(r.read_varint(), 1);
        assert_eq!([(); 3].map(|()| r.read_varint()), [7, 1, 2]);
        assert_eq!(r.read_bits(1), 0);
        assert_eq!([(); 3].map(|()| r.read_varint()), [300, 9, 8]);
        assert_eq!(r.read_bits(1), 1);
        assert_eq!([(); 3].map(|()| r.read_svarint()), [-5, 6, 0]);
        assert!(!r.exhausted);
        assert_eq!(r.bit_pos, w.bit_length() as i64);
    }

    #[test]
    fn the_lag_goes_with_any_button_or_when_players_are_solid() {
        let mut row = row();
        row[13] = 1.0;
        row[11] = -1.0;
        let solid = FpsCommand::from_row(&row).unwrap();
        // The lag, no bracket, no target.
        assert_eq!(written(&solid, &[]).bit_length(), 67 + 12);
        row[10] = -1.0;
        let unknown = FpsCommand::from_row(&row).unwrap();
        assert_eq!(written(&unknown, &[]).bit_length(), 67);
        row[13] = 0.0;
        row[8] = 2.0;
        row[10] = 5000.0;
        let reload = FpsCommand::from_row(&row).unwrap();
        let w = written(&reload, &[]);
        let mut r = Reader::new(&w.bytes);
        r.read_bits(49);
        r.read_bits(18);
        assert_eq!(r.read_bits(10), 1023);
    }

    #[test]
    fn a_row_of_another_length_is_refused() {
        assert_eq!(FpsCommand::from_row(&[0.0; ROW - 1]), None);
        assert_eq!(FpsCommand::from_row(&[0.0; ROW + 2]), None);
    }

    #[test]
    fn the_row_names_the_width_of_the_weapon_index() {
        let mut row = row().to_vec();
        row[8] = 1.0;
        row[9] = 700.0;
        let bits = |row: &[f64]| written(&FpsCommand::from_row(row).unwrap(), &[]).bit_length();
        let plain = bits(&row);
        row.push(10.0);
        assert_eq!(bits(&row), plain + 2);
        let w = written(&FpsCommand::from_row(&row).unwrap(), &[]);
        let mut r = Reader::new(&w.bytes);
        r.read_bits(49 + 4);
        r.read_bits(13 + 32);
        assert_eq!(r.read_bits(10), 700);
    }
}
