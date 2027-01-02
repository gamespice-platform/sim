//! Save names and the folder listing of `GSSaveStoreFile` and `GSSaveSlots`.
use godot::classes::DirAccess;
use godot::prelude::*;

/// 1 to `max` characters of a-z, 0-9 and `marks`.
fn named(text: &str, max: usize, marks: &[char]) -> bool {
    !text.is_empty()
        && text.chars().count() <= max
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || marks.contains(&c))
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimSave {}

#[godot_api]
impl GSSimSave {
    #[func]
    fn valid_key(key: GString) -> bool {
        crate::calls::hit("GSSimSave.valid_key");
        let key = key.to_string();
        !key.starts_with('.') && named(&key, 96, &['_', '-', '.'])
    }
    #[func]
    fn valid_id(slot: GString) -> bool {
        crate::calls::hit("GSSimSave.valid_id");
        named(&slot.to_string(), 64, &['_', '-'])
    }
    /// The keys in `directory`: every file ending in `suffix`, with it cut off.
    #[func]
    fn keys(directory: GString, suffix: GString) -> PackedStringArray {
        crate::calls::hit("GSSimSave.keys");
        let mut out = PackedStringArray::new();
        if !DirAccess::dir_exists_absolute(&directory) {
            return out;
        }
        let suffix = suffix.to_string();
        for file in DirAccess::get_files_at(&directory).as_slice() {
            if let Some(key) = file.to_string().strip_suffix(&suffix) {
                out.push(key);
            }
        }
        out
    }
}
