//! Shared gs-audio PCM cache: preserve the worker and budgeted main-thread paths.
use super::{GSSimShotFrame, PCM};
use godot::classes::{
    AudioServer, AudioStream, AudioStreamPlayback, AudioStreamWav, Engine, Os, SceneTree, Script,
    Time, WorkerThreadPool, audio_stream_wav::Format,
};
use godot::prelude::*;
/// Decodes on the worker pool at once: the pool is shared with whatever else the game threads.
const JOBS: usize = 2;
/// Without threads: decodes waiting at most; a further sound plays compressed until one is done.
const SLICE_QUEUE: usize = 48;
type Stream = Gd<AudioStream>;
type Wav = Gd<AudioStreamWav>;
fn class() -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(PCM).ok()
}
pub(super) fn threaded() -> bool {
    let os = Os::singleton();
    os.get_processor_count() > 1 && (!os.has_feature("web") || os.has_feature("threads"))
}
fn wav(frames: &PackedVector2Array, rate: i32) -> Option<Wav> {
    if frames.is_empty() || rate <= 0 {
        return None;
    }
    let stereo = frames.as_slice().iter().any(|p| p.x != p.y);
    let size = frames.len() * 8;
    let mut data = Vec::with_capacity(44 + size);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(36 + size as u32).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&3u16.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 8).to_le_bytes());
    data.extend_from_slice(&8u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&(size as u32).to_le_bytes());
    for p in frames.as_slice() {
        data.extend_from_slice(&(p.x * 0.5).to_le_bytes());
        data.extend_from_slice(&(p.y * 0.5).to_le_bytes());
    }
    let options = vdict! {"force/8_bit"=>false,"force/mono"=>!stereo,"force/max_rate"=>false,"force/max_rate_hz"=>44100i64,
    "edit/trim"=>false,"edit/normalize"=>false,"edit/loop_mode"=>0i64,"edit/loop_begin"=>0i64,"edit/loop_end"=>-1i64,"compress/mode"=>0i64};
    let wav = AudioStreamWav::load_from_buffer_ex(&PackedByteArray::from(data))
        .options(&options)
        .done()?;
    (wav.get_format() == Format::FORMAT_16_BITS).then_some(wav)
}
fn decode(stream: Stream, rate: i32, mut out: VarArray) {
    let wanted = (stream.get_length() * rate as f64).ceil() as usize;
    if wanted == 0 || rate <= 0 {
        return;
    }
    let Some(mut playback) = stream.instantiate_playback() else {
        return;
    };
    playback.start();
    let mut frames = PackedVector2Array::new();
    while frames.len() < wanted {
        let chunk = playback.mix_audio(1.0, (wanted - frames.len()).min(4096) as i32);
        if chunk.is_empty() {
            break;
        }
        frames.extend_from_slice(chunk.as_slice());
    }
    playback.stop();
    if let Some(wav) = wav(&frames, rate) {
        out.push(&wav.to_variant());
    }
}
fn finish(script: &mut Gd<Script>, key: &Variant, reserved: i64, wav: Option<Wav>) {
    let mut bytes = script.get("_bytes").to::<i64>() - reserved;
    if let Some(wav) = wav {
        bytes += wav.get_data().len() as i64;
        script.get("_copies").to::<VarDictionary>().set(key, &wav);
        script.get("_is_copy").to::<VarDictionary>().set(&wav, true);
    } else {
        script.get("_skipped").to::<VarDictionary>().set(key, true);
    }
    script.set("_bytes", &bytes.to_variant());
}
fn collect(script: &mut Gd<Script>, wait: bool) {
    let mut jobs = script.get("_jobs").to::<VarDictionary>();
    if jobs.is_empty() {
        return;
    }
    let mut workers = WorkerThreadPool::singleton();
    for key in jobs.keys_array().iter_shared() {
        let row = jobs.at(&key).to::<VarArray>();
        let task = row.at(0).to::<i64>();
        if !wait && !workers.is_task_completed(task) {
            continue;
        }
        workers.wait_for_task_completion(task);
        jobs.remove(&key);
        let out = row.at(1).to::<VarArray>();
        finish(
            script,
            &key,
            row.at(2).to(),
            out.get(0).and_then(|v| v.try_to().ok()),
        );
    }
}
fn tree() -> Option<Gd<SceneTree>> {
    Engine::singleton().get_main_loop()?.try_cast().ok()
}
fn slice(script: &mut Gd<Script>, key: &GString, stream: &Stream, rate: i32, cost: i64) -> bool {
    let mut slices = script.get("_slices").to::<VarDictionary>();
    if slices.len() >= SLICE_QUEUE {
        return false;
    }
    let wanted = (stream.get_length() * rate as f64).ceil() as i64;
    slices.set(
        key,
        &varray![
            &Variant::nil(),
            &VarArray::new(),
            wanted,
            rate,
            cost,
            stream,
            0i64
        ],
    );
    if !script.get("_pumping").booleanize()
        && let Some(mut tree) = tree()
    {
        tree.connect("process_frame", &script.callable("pump"));
        script.set("_pumping", &true.to_variant());
    }
    true
}
fn step(script: &mut Gd<Script>, slices: &mut VarDictionary) {
    let key = slices.keys_array().at(0);
    let mut job = slices.at(&key).to::<VarArray>();
    if job.at(0).is_nil() {
        let stream = job.at(5).to::<Stream>();
        if let Some(mut playback) = stream.instantiate_playback() {
            playback.start();
            job.set(0, &playback.to_variant());
        } else {
            slices.remove(&key);
            finish(script, &key, job.at(4).to(), None);
        }
        return;
    }
    let mut playback = job.at(0).to::<Gd<AudioStreamPlayback>>();
    let want = job.at(2).to::<i64>();
    let done = job.at(6).to::<i64>();
    let mut chunks = job.at(1).to::<VarArray>();
    if done < want {
        let chunk = playback.mix_audio(1.0, (want - done).min(2048) as i32);
        if chunk.is_empty() {
            job.set(2, done);
        } else {
            chunks.push(&chunk.to_variant());
            job.set(6, done + chunk.len() as i64);
        }
        return;
    }
    playback.stop();
    let mut frames = PackedVector2Array::new();
    for chunk in chunks.iter_shared() {
        frames.extend_from_slice(chunk.to::<PackedVector2Array>().as_slice());
    }
    slices.remove(&key);
    finish(script, &key, job.at(4).to(), wav(&frames, job.at(3).to()));
}
fn pump(script: &mut Gd<Script>, usec: i64) {
    let budget = if usec < 0 {
        script.get("slice_usec").to::<i64>()
    } else {
        usec
    };
    let until = Time::singleton()
        .get_ticks_usec()
        .saturating_add(budget.max(0) as u64);
    let mut slices = script.get("_slices").to::<VarDictionary>();
    while !slices.is_empty() {
        step(script, &mut slices);
        if Time::singleton().get_ticks_usec() >= until {
            break;
        }
    }
    if slices.is_empty() && script.get("_pumping").booleanize() {
        script.set("_pumping", &false.to_variant());
        let call = script.callable("pump");
        if let Some(mut tree) = tree()
            && tree.is_connected("process_frame", &call)
        {
            tree.disconnect("process_frame", &call);
        }
    }
}
pub(super) fn copy(
    script: &mut Gd<Script>,
    key: &GString,
    stream: &Stream,
    max: f64,
    budget: i64,
) -> Option<Stream> {
    let copies = script.get("_copies").to::<VarDictionary>();
    if let Some(hit) = copies.get(key) {
        return hit.try_to().ok();
    }
    let mut skipped = script.get("_skipped").to::<VarDictionary>();
    if key.is_empty()
        || skipped.contains_key(key)
        || script
            .get("_slices")
            .to::<VarDictionary>()
            .contains_key(key)
    {
        return None;
    }
    let mut jobs = script.get("_jobs").to::<VarDictionary>();
    if jobs.contains_key(key) {
        collect(script, false);
        return copies.get(key).and_then(|v| v.try_to().ok());
    }
    if !stream.is_class("AudioStreamOggVorbis") && !stream.is_class("AudioStreamMP3") {
        skipped.set(key, true);
        return None;
    }
    let rate = AudioServer::singleton().get_mix_rate() as i32;
    let seconds = stream.get_length();
    let cost = (seconds * rate as f64) as i64 * 4;
    let sliced = script.get("slice_always").booleanize() || !threaded();
    let budget = if sliced {
        budget.min(24 * 1024 * 1024)
    } else {
        budget
    };
    if seconds <= 0.0 || seconds > max || script.get("_bytes").to::<i64>() + cost > budget {
        return None;
    }
    if sliced {
        if !slice(script, key, stream, rate, cost) {
            return None;
        }
    } else {
        if jobs.len() >= JOBS {
            collect(script, false);
            if jobs.len() >= JOBS {
                return None;
            }
        }
        let out = VarArray::new();
        let call = script.callable("decode").bind(vslice![*stream, rate, out]);
        let task = WorkerThreadPool::singleton()
            .add_task_ex(&call)
            .description("gs-audio pcm")
            .done();
        jobs.set(key, &varray![task, &out, cost]);
    }
    let bytes = script.get("_bytes").to::<i64>() + cost;
    script.set("_bytes", &bytes.to_variant());
    None
}
/// One round of the warm-up queue (`_warm` rows: key, stream or null, resolver, longest, budget), oldest
/// first, for `usec` microseconds (0: all of it; at least one item).
fn warm(script: &mut Gd<Script>, usec: i64) {
    collect(script, false);
    let clock = Time::singleton();
    let until = clock.get_ticks_usec().saturating_add(usec.max(0) as u64);
    let copies = script.get("_copies").to::<VarDictionary>();
    let skipped = script.get("_skipped").to::<VarDictionary>();
    let jobs = script.get("_jobs").to::<VarDictionary>();
    let slices = script.get("_slices").to::<VarDictionary>();
    let mut rows = script.get("_warm").to::<VarArray>();
    let sliced = script.get("slice_always").booleanize() || !threaded();
    let mut kept = 0;
    let mut at = 0;
    while at < rows.len() {
        let mut row = rows.at(at).to::<VarArray>();
        let key = row.at(0).to::<GString>();
        let known = copies.contains_key(&key);
        if known || skipped.contains_key(&key) {
            rows.remove(at);
            kept += i64::from(known);
            continue;
        }
        if jobs.contains_key(&key) || slices.contains_key(&key) {
            at += 1; // decoding; collected or pumped elsewhere
            continue;
        }
        let mut stream = row.at(1).try_to::<Stream>().ok();
        if stream.is_none() {
            let resolver = row.at(2).to::<Callable>();
            if resolver.is_valid() {
                stream = resolver.call(vslice![key]).try_to().ok();
            }
            let Some(found) = &stream else {
                rows.remove(at);
                continue;
            };
            row.set(1, &found.to_variant());
        }
        let full = if sliced {
            slices.len() >= SLICE_QUEUE
        } else {
            jobs.len() >= JOBS
        };
        if full {
            at += 1; // no room yet: the next frame's turn
        } else if let Some(stream) = &stream {
            copy(script, &key, stream, row.at(3).to(), row.at(4).to());
            if jobs.contains_key(&key) || slices.contains_key(&key) {
                at += 1;
            } else {
                // Taken at once, or refused (too long, over budget).
                rows.remove(at);
                kept += i64::from(copies.contains_key(&key));
            }
        }
        if usec > 0 && clock.get_ticks_usec() >= until {
            break;
        }
    }
    if kept > 0 {
        let total = script.get("_warm_kept").to::<i64>() + kept;
        script.set("_warm_kept", &total.to_variant());
    }
    if rows.is_empty() && script.get("_warm_connected").booleanize() {
        script.set("_warm_connected", &false.to_variant());
        let call = script.callable("_warm_tick");
        if let Some(mut tree) = tree()
            && tree.is_connected("process_frame", &call)
        {
            tree.disconnect("process_frame", &call);
        }
    }
}
#[godot_api(secondary)]
impl GSSimShotFrame {
    #[func]
    fn pcm_warm_step(usec: i64) {
        crate::calls::hit("GSSimShotFrame.pcm_warm_step");
        if let Some(mut script) = class() {
            warm(&mut script, usec)
        }
    }
    #[func]
    fn pcm_copy_for(key: GString, stream: Stream, max: f64, budget: i64) -> Stream {
        class()
            .and_then(|mut script| copy(&mut script, &key, &stream, max, budget))
            .unwrap_or(stream)
    }
    #[func]
    fn pcm_decode(stream: Stream, rate: i32, out: VarArray) {
        decode(stream, rate, out)
    }
    #[func]
    fn pcm_wav(frames: PackedVector2Array, rate: i32) -> Option<Wav> {
        wav(&frames, rate)
    }
    #[func]
    fn pcm_collect(wait: bool) {
        if let Some(mut script) = class() {
            collect(&mut script, wait)
        }
    }
    #[func]
    fn pcm_pump(usec: i64) {
        if let Some(mut script) = class() {
            pump(&mut script, usec)
        }
    }
    #[func]
    fn pcm_threaded() -> bool {
        threaded()
    }
}
