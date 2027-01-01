//! `GSSimReplayPlay`: the records a `GSReplayPlayer` plays up to a tick.

use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

const FLAG_KEYFRAME: i64 = 1 << 1;

names!(Keys {
    records = "_records",
    at = "_rec_i",
    chunk = "_chunk_i",
    channels = "_channels",
    done = "_done",
    playing = "_playing",
    played = "_played",
    seeking = "is_seeking",
    file,
    tick,
    flags,
    channel,
    ok,
    chunk_count,
    load_chunk = "_load_chunk",
    record_played,
    finished,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayPlay {
    k: Keys,
}

#[godot_api]
impl GSSimReplayPlay {
    /// Emits `record_played` for every record up to `target`, loading chunks as they run out, and `finished` after
    /// the last one of a playback. How many it played. The cursor is on the player before each signal, so a listener
    /// may seek, pause or stop; nothing here is borrowed for writing.
    #[func(gd_self)]
    pub(crate) fn emit_through(this: Gd<Self>, mut player: Gd<Object>, target: i64) -> i64 {
        crate::calls::hit("GSSimReplayPlay.emit_through");
        let me = this.bind();
        let k = &me.k;
        let mut count = 0;
        loop {
            let records: AnyArray = player
                .get(&k.records)
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_array());
            let mut at = read::<i64>(&player, &k.at);
            if at >= records.len() as i64 {
                if !Self::next_chunk(k, &mut player) {
                    return count;
                }
                continue;
            }
            let channels: AnyDictionary = player
                .get(&k.channels)
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_dict());
            // To the end of the chunk, or to the first record a listener hears.
            let mut heard = None;
            while heard.is_none() && at < records.len() as i64 {
                let record = records
                    .get(at as usize)
                    .and_then(|r| r.try_to::<Gd<Object>>().ok());
                if record
                    .as_ref()
                    .is_some_and(|r| read::<i64>(r, &k.tick) > target)
                {
                    write(&mut player, &k.at, at);
                    return count;
                }
                at += 1;
                // Linear playback already holds a keyframe's state; it only matters to a seek.
                heard = record.filter(|r| {
                    read::<i64>(r, &k.flags) & FLAG_KEYFRAME == 0
                        && (channels.is_empty() || channels.contains_key(&r.get(&k.channel)))
                });
            }
            write(&mut player, &k.at, at);
            if let Some(record) = heard {
                count += 1;
                let played = read::<i64>(&player, &k.played);
                write(&mut player, &k.played, played + 1);
                player.emit_signal(&k.record_played, &[record.to_variant()]);
                if !player.is_instance_valid() {
                    return count;
                }
            }
        }
    }
}

impl GSSimReplayPlay {
    /// Loads the chunk after this one. False at the end of the file, which a playback says once, or when it fails.
    fn next_chunk(k: &Keys, player: &mut Gd<Object>) -> bool {
        let next = read::<i64>(player, &k.chunk) + 1;
        let chunks = held::<Object>(player, &k.file).map_or(0, |mut file| {
            file.call(&k.chunk_count, &[])
                .try_to_relaxed::<i64>()
                .unwrap_or_default()
        });
        if next >= chunks {
            if !read::<bool>(player, &k.seeking) && !read::<bool>(player, &k.done) {
                write(player, &k.done, true);
                write(player, &k.playing, false);
                player.emit_signal(&k.finished, &[]);
            }
            return false;
        }
        player
            .call(&k.load_chunk, &[next.to_variant()])
            .try_to::<Gd<Object>>()
            .is_ok_and(|result| read::<bool>(&result, &k.ok))
    }
}
