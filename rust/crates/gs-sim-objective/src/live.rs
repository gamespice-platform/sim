//! One objective's state as the script's object holds it, field by field, for a host whose script object stays the
//! truth: read every field, run the tick, write back what differs. One list serves both directions.

use crate::{
    Area, Bomb, BombState, Capture, Flag, FlagState, Follower, FollowerState, Holdout, Objective,
    Payload, Phase, Rescue, Rules, State,
};
use gs_sim_math::Vec3;

/// One field, open for reading or replacing.
pub enum Field<'a> {
    Int(&'a mut i64),
    Float(&'a mut f64),
    Flag(&'a mut bool),
    At(&'a mut Vec3),
    Who(&'a mut Option<i64>),
    /// Team to a number, in order.
    Teams(&'a mut Vec<(i64, i64)>),
    /// Participant to a number, in order.
    Credits(&'a mut Vec<(i64, i64)>),
    /// A set of names, in order.
    Names(&'a mut Vec<String>),
    Followers(&'a mut Vec<Follower>),
}

pub trait Fields {
    /// `name` is the script's variable. The same objective always lists the same fields in the same order.
    fn field(&mut self, name: &'static str, value: Field);
}

macro_rules! numbered {
    ($f:expr, $name:literal, $slot:expr, $ty:ident: $first:ident $(, $n:literal => $other:ident)*) => {{
        let mut n = $slot as i64;
        $f.field($name, Field::Int(&mut n));
        $slot = match n {
            $($n => $ty::$other,)*
            _ => $ty::$first,
        };
    }};
}

/// A follower's state from the script's number.
pub fn follower_state(n: i64) -> FollowerState {
    match n {
        1 => FollowerState::Following,
        2 => FollowerState::Rescued,
        3 => FollowerState::Lost,
        _ => FollowerState::Waiting,
    }
}

impl Capture {
    fn fields(&mut self, f: &mut impl Fields) {
        f.field("_remaining", Field::Float(&mut self.remaining));
        f.field("_total", Field::Float(&mut self.total));
        f.field("_capturing_team", Field::Int(&mut self.capturing_team));
        f.field("_blocked", Field::Flag(&mut self.blocked));
        f.field("_attempt", Field::Int(&mut self.attempt));
        f.field("_block_credit", Field::Credits(&mut self.block_credit));
        f.field("_recovery_until", Field::Int(&mut self.recovery_until));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
    }
}

impl Bomb {
    fn fields(&mut self, f: &mut impl Fields) {
        numbered!(f, "state", self.state, BombState: Held, 1 => Dropped, 2 => Planting, 3 => Planted,
            4 => Defusing, 5 => Defused, 6 => Exploded);
        f.field("carrier", Field::Who(&mut self.carrier));
        f.field("at", Field::At(&mut self.at));
        f.field("_actor", Field::Who(&mut self.actor));
        f.field("_actor_ticks", Field::Float(&mut self.actor_ticks));
        f.field("_actor_total", Field::Float(&mut self.actor_total));
        f.field("_fuse_left", Field::Float(&mut self.fuse_left));
        f.field("_with_kit", Field::Flag(&mut self.with_kit));
        f.field("_planted_by", Field::Who(&mut self.planted_by));
        f.field("_defusing_team", Field::Int(&mut self.defusing_team));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
    }
}

impl Payload {
    fn fields(&mut self, f: &mut impl Fields) {
        f.field("distance", Field::Float(&mut self.distance));
        f.field("floor_distance", Field::Float(&mut self.floor_distance));
        f.field("speed_level", Field::Int(&mut self.speed_level));
        f.field("_idle_ticks", Field::Int(&mut self.idle_ticks));
        f.field("_receding", Field::Flag(&mut self.receding));
        f.field("_pushers", Field::Int(&mut self.pushers));
        f.field("_pushing_team", Field::Int(&mut self.pushing_team));
        f.field("_blocked", Field::Flag(&mut self.blocked));
        f.field("_latched", Field::Names(&mut self.latched));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
        f.field("_total", Field::Float(&mut self.total));
    }
}

impl Flag {
    fn fields(&mut self, f: &mut impl Fields) {
        numbered!(f, "state", self.state, FlagState: Home, 1 => Carried, 2 => Dropped);
        f.field("carrier", Field::Who(&mut self.carrier));
        f.field("at", Field::At(&mut self.at));
        f.field("return_left", Field::Int(&mut self.return_left));
        f.field("captures", Field::Int(&mut self.captures));
        f.field("dropper", Field::Who(&mut self.dropper));
        f.field("pickup_delay_left", Field::Int(&mut self.pickup_delay_left));
        f.field("_carrier_team", Field::Int(&mut self.carrier_team));
        f.field("_home", Field::At(&mut self.home));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
    }
}

impl Rescue {
    fn fields(&mut self, f: &mut impl Fields) {
        f.field("followers", Field::Followers(&mut self.followers));
        f.field("_rescued", Field::Int(&mut self.rescued));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
    }
}

impl Holdout {
    fn fields(&mut self, f: &mut impl Fields) {
        f.field("clocks", Field::Teams(&mut self.clocks));
        f.field("_leader", Field::Int(&mut self.leader));
        f.field("_last_fraction", Field::Float(&mut self.last_fraction));
    }
}

impl Objective {
    /// Every field the script's object of this kind holds, the base's four first.
    pub fn fields(&mut self, f: &mut impl Fields) {
        let base = &mut self.base;
        numbered!(f, "phase", base.phase, Phase: Locked, 1 => Idle, 2 => Active, 3 => Contested,
            4 => Complete, 5 => Failed);
        f.field("owner_team", Field::Int(&mut base.owner));
        f.field("tick", Field::Int(&mut base.tick));
        f.field("locked", Field::Flag(&mut base.locked));
        match &mut self.state {
            State::Capture(k) => k.fields(f),
            State::Bomb(k) => k.fields(f),
            State::Payload(k) => k.fields(f),
            State::Flag(k) => k.fields(f),
            State::Rescue(k) => k.fields(f),
            State::Holdout(k) => k.fields(f),
        }
    }

    /// Where the next tick counts people, so a host asks the teams of those alone. None: it counts nobody.
    pub fn counted_area(&self, rules: &Rules) -> Option<Area> {
        if self.base.phase.finished() || !rules.live {
            return None;
        }
        match &self.state {
            State::Capture(_) => Some(self.def.area.unwrap_or_default()),
            State::Payload(k) => {
                let mut here = self.def.area.unwrap_or_default();
                here.centre = self.def.point_at(k.distance);
                here.radius = self.def.payload_push_radius;
                Some(here)
            }
            State::Holdout(_)
                if !self.base.locked
                    && (self.def.holdout_all_teams || self.def.holdout_requires_presence) =>
            {
                Some(self.def.area.unwrap_or_default())
            }
            _ => None,
        }
    }

    /// The participants the next tick looks up by key: a flag's carrier, who plants or defuses, a follower's leader.
    pub fn followed(&self, out: &mut Vec<i64>) {
        match &self.state {
            State::Flag(k) if k.state == FlagState::Carried => out.extend(k.carrier),
            State::Bomb(k) => out.extend(k.actor),
            State::Rescue(k) => out.extend(
                k.followers
                    .iter()
                    .filter(|f| f.state == FollowerState::Following)
                    .filter_map(|f| f.leader),
            ),
            _ => {}
        }
    }
}
