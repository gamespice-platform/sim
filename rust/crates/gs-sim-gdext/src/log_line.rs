//! One line into `GSLog`, for code that has no script method to log through.
use godot::prelude::*;
use std::cell::RefCell;

thread_local!(static LOG: RefCell<Option<Gd<Object>>> = const { RefCell::new(None) });

/// `level` is the `GSLog` function: `trace`, `debug`, `info`, `warn` or `error`.
pub(crate) fn line(level: &str, channel: &str, message: &str, fields: &VarDictionary) {
    let log = LOG.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.is_none() {
            *kept = crate::zz_tick::global("GSLog");
        }
        kept.clone()
    });
    if let Some(mut log) = log {
        log.call(level, vslice![channel, message, *fields]);
    }
}
