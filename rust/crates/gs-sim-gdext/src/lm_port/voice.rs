//! `GSSimLookAtMeVoice`: what the voice router asks of Look At Me for each packet. Where a talker and a listener stand,
//! whether a wall is between them, and the witches hearing whoever talks. The services keep this object; the router's
//! callables do not. A script answers only where a mod overrides the rule.

use godot::classes::PhysicsRayQueryParameters3D;
use godot::prelude::*;

use super::tick::space;
use crate::names::{alive, names, read, read_dict, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

static SERVICES: Stock = Stock::new("lm_services.gd", &["_position_of"]);
static GAME: Stock = Stock::new("lm_game.gd", &["hear_voice"]);
/// A head above the feet, in metres.
const HEAD: f32 = 1.6;

names!(Keys {
    game,
    link,
    bridge,
    speaker_keys,
    _key_of_peer,
    players,
    _position_of,
    hear_voice
});

names!(EarKeys {
    players,
    config,
    witch_hear_voice,
    witch_voice_seconds,
    voice_left
});

fn player(game: &Obj, key: &Variant, players: &StringName) -> Option<Obj> {
    read_dict(game, players)
        .get(key)?
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
}

/// The witches near `key` hear them for `witch_voice_seconds`.
pub(super) fn speaks(game: &Obj, key: &Variant, k: &EarKeys) {
    let Some(config) = alive::<Object>(game, &k.config) else {
        return;
    };
    if !read::<bool>(&config, &k.witch_hear_voice) {
        return;
    }
    if let Some(mut talker) = player(game, key, &k.players) {
        write(
            &mut talker,
            &k.voice_left,
            config.get(&k.witch_voice_seconds),
        );
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeVoice {
    /// The services, by id: they own this object, and a reference back would keep both.
    services: Option<InstanceId>,
    mask: u32,
    k: Keys,
    ear: EarKeys,
}

#[godot_api]
impl GSSimLookAtMeVoice {
    /// Answers for `services`; a wall is whatever stands on `mask`.
    #[func]
    fn follow(&mut self, services: Obj, mask: u32) {
        crate::calls::hit("GSSimLookAtMeVoice.follow");
        self.services = Some(services.instance_id());
        self.mask = mask;
    }

    /// The router's `position_fn`.
    #[func]
    fn position(&self, peer: i64) -> Vector3 {
        crate::calls::hit("GSSimLookAtMeVoice.position");
        match self.services() {
            Some(mut services) if SERVICES.own(&services) != 0 => services
                .call(&self.k._position_of, &[peer.to_variant()])
                .try_to()
                .unwrap_or_default(),
            _ => self.stands(peer),
        }
    }

    /// Where `peer`'s player is, whatever a script overrides: the stock `_position_of` is this.
    #[func]
    fn stands(&self, peer: i64) -> Vector3 {
        crate::calls::hit("GSSimLookAtMeVoice.stands");
        self.place(peer).unwrap_or_default()
    }

    /// The router's `occlusion_fn`: whether a wall is between the two heads.
    #[func]
    fn between(&self, listener_at: Vector3, speaker_at: Vector3) -> bool {
        crate::calls::hit("GSSimLookAtMeVoice.between");
        let Some(mut space) = self.game().as_ref().and_then(space) else {
            return false;
        };
        let lift = Vector3::UP * HEAD;
        let Some(mut query) =
            PhysicsRayQueryParameters3D::create(listener_at + lift, speaker_at + lift)
        else {
            return false;
        };
        query.set_collision_mask(self.mask);
        !space.intersect_ray(&query).is_empty()
    }

    /// The router's `speech_relayed`: only a packet it relayed, so a muted or rate-limited talker is no sound.
    #[func]
    fn heard(&self, speaker: i64, _listeners: i64) {
        crate::calls::hit("GSSimLookAtMeVoice.heard");
        let (Some(mut game), Some(key)) = (self.game(), self.key(speaker)) else {
            return;
        };
        if GAME.own(&game) != 0 {
            game.call(&self.k.hear_voice, &[key]);
        } else {
            speaks(&game, &key, &self.ear);
        }
    }
}

impl GSSimLookAtMeVoice {
    fn services(&self) -> Option<Obj> {
        Gd::try_from_instance_id(self.services?).ok()
    }

    fn game(&self) -> Option<Obj> {
        alive(&self.services()?, &self.k.game)
    }

    /// The player key of `peer`: the JOINs' first, then the seats', as the bridge's `key_of_peer`.
    fn key(&self, peer: i64) -> Option<Variant> {
        let link = alive::<Object>(&self.services()?, &self.k.link)?;
        let bridge = alive::<Object>(&link, &self.k.bridge)?;
        read_dict(&bridge, &self.k.speaker_keys)
            .get(peer)
            .or_else(|| read_dict(&bridge, &self.k._key_of_peer).get(peer))
    }

    fn place(&self, peer: i64) -> Option<Vector3> {
        let player = player(&self.game()?, &self.key(peer)?, &self.k.players)?;
        let body = player.try_cast::<Node3D>().ok()?;
        body.is_inside_tree().then(|| body.get_global_position())
    }
}
