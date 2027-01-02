//! `GSSimFcPaths`: where Fatal Contact's own files are. A delivered pack mounts at `res://gs_cloud/<id>/<version>/`, so
//! the game's `fc_paths.gd` says where it was loaded from and `res://game/...` is read from there.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use godot::prelude::*;

/// The mount, empty while the game is built in. Shared: the server may tick on another thread.
static ROOT: Mutex<String> = Mutex::new(String::new());
/// Rises when the root changes, so what was loaded from the old one is looked up again.
static MOUNTS: AtomicU64 = AtomicU64::new(0);

pub(super) fn mounts() -> u64 {
    MOUNTS.load(Ordering::Acquire)
}

/// `FcPaths.rebase` of a game file's path; an addon stays where it is.
pub(crate) fn rebase(path: &str) -> String {
    let root = ROOT.lock().unwrap_or_else(PoisonError::into_inner);
    match path.strip_prefix("res://") {
        Some(file)
            if !root.is_empty()
                && !file.starts_with("addons/")
                && !path.starts_with(root.as_str()) =>
        {
            format!("{}/{file}", root.trim_end_matches('/'))
        }
        _ => path.to_owned(),
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPaths {}

#[godot_api]
impl GSSimFcPaths {
    /// The game's files are under [param root] from now on: `res://` built in, the mount prefix delivered.
    #[func]
    fn mount(root: GString) {
        let root = root.to_string();
        let root = if root == "res://" {
            String::new()
        } else {
            root
        };
        let mut now = ROOT.lock().unwrap_or_else(PoisonError::into_inner);
        if *now != root {
            *now = root;
            MOUNTS.fetch_add(1, Ordering::Release);
        }
    }
}
