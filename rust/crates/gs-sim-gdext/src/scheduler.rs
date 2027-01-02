//! The scheduler owns its frame callback. Worker completions are detached under the queue lock
//! and delivered after releasing it, since a finished job can submit more work immediately.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::names::{held, names, read, read_array, write};
use crate::stock::Stock;
use godot::classes::{RefCounted, Time};
use godot::prelude::*;
use std::rc::Rc;

names!(Keys{
    main="_main_queue",thread="_thread_queue",running="_running_on_threads",completed="_completed",mutex="_mutex",
    frame_budget_ms,boost_budget_ms,boost_until="_boost_until_ms",steps_per_budget_check,
    state,step,progress="_progress",report="report_progress",last="_last_reported_progress",progressed,
    finish="_finish_job",job_finished,idle,
});

static JOB: Stock = Stock::new("gs_job.gd", &["is_settled", "report_progress"]);
static SCHEDULER: Stock = Stock::new(
    "gs_scheduler.gd",
    &["_finish_job", "is_idle", "pending_count"],
);

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSchedulerNode {
    base: Base<Node>,
    keys: Rc<Keys>,
}

#[godot_api]
impl INode for GSSimSchedulerNode {
    fn process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Node>();
        let keys = self.keys.clone();
        let _free = self.base_mut();
        frame(&mut node, &keys);
    }
}

fn settled(job: &mut Gd<Object>, k: &Keys) -> bool {
    if JOB.own(job) & 1 != 0 {
        return job.call("is_settled", &[]).booleanize();
    }
    matches!(read::<i64>(job, &k.state), 2 | 3)
}

fn report(job: &mut Gd<Object>, k: &Keys) {
    if JOB.own(job) & 2 != 0 {
        job.call(&k.report, &[]);
        return;
    }
    let fraction = job
        .call(&k.progress, &[])
        .try_to_relaxed::<f64>()
        .unwrap_or(-1.0);
    if fraction < 0.0 || (fraction < 1.0 && (fraction - read::<f64>(job, &k.last)).abs() < 0.001) {
        return;
    }
    write(job, &k.last, fraction);
    job.emit_signal(&k.progressed, &[fraction.to_variant()]);
}

fn finish(node: &mut Gd<Node>, job: &mut Gd<Object>, k: &Keys) {
    if !settled(job, k) || SCHEDULER.own(node) & 1 != 0 {
        node.call(&k.finish, &[job.to_variant()]);
    } else {
        node.emit_signal(&k.job_finished, &[job.to_variant()]);
    }
}

fn frame(node: &mut Gd<Node>, k: &Keys) {
    let Some(mut mutex) = held::<RefCounted>(node, &k.mutex) else {
        return;
    };
    mutex.call("lock", &[]);
    let mut completed = read_array(node, &k.completed);
    let ready: Vec<_> = completed
        .iter_shared()
        .filter_map(|v| v.try_to::<Gd<Object>>().ok())
        .collect();
    completed.clear();
    mutex.call("unlock", &[]);
    for mut job in ready {
        finish(node, &mut job, k)
    }
    let time = Time::singleton();
    let budget = if (time.get_ticks_msec() as i64) < read::<i64>(node, &k.boost_until) {
        &k.boost_budget_ms
    } else {
        &k.frame_budget_ms
    };
    let deadline = time
        .get_ticks_usec()
        .saturating_add((read::<f64>(node, budget) * 1000.0) as u64);
    let interval = read::<i64>(node, &k.steps_per_budget_check).max(1);
    let mut steps = 0;
    let mut main = read_array(node, &k.main);
    while let Some(value) = main.get(0) {
        let Ok(mut job) = value.try_to::<Gd<Object>>() else {
            main.remove(0);
            continue;
        };
        let done = settled(&mut job, k);
        if !done {
            steps += 1
        }
        if done || !job.call(&k.step, &[]).booleanize() {
            // A step can cancel the queue or submit a replacement while its result is delivered.
            if main.get(0).as_ref() == Some(&value) {
                main.remove(0);
            }
            if !done {
                report(&mut job, k)
            }
            finish(node, &mut job, k);
            continue;
        }
        if steps % interval == 0 {
            report(&mut job, k)
        }
        if time.get_ticks_usec() >= deadline {
            report(&mut job, k);
            return;
        }
    }
    let idle = if SCHEDULER.own(node) & 6 != 0 {
        node.call("is_idle", &[]).booleanize()
    } else {
        mutex.call("lock", &[]);
        let idle = read_array(node, &k.thread).is_empty()
            && read::<i64>(node, &k.running) == 0
            && read_array(node, &k.completed).is_empty();
        mutex.call("unlock", &[]);
        idle
    };
    if idle {
        node.set_process(false);
        node.emit_signal(&k.idle, &[]);
    }
}
