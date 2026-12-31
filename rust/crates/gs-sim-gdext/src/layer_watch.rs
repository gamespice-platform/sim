//! `GSSimLayerWatch`: whether anything a server follows on its game (a layer a map or mode change rebuilds, a flag, a tree
//! group) is another one than at the last look, in one call a tick. The script is told only that something changed.

use godot::classes::Node;
use godot::prelude::*;

/// A value as last seen. An object is its id: comparing ids is safe once the object is freed.
#[derive(PartialEq, Default)]
enum Seen {
    #[default]
    Unread,
    Nil,
    Object(InstanceId),
    Value(Variant),
}

impl Seen {
    fn of(value: &Variant) -> Self {
        if value.is_nil() {
            Self::Nil
        } else if value.get_type() == VariantType::OBJECT {
            value.object_id_unchecked().map_or(Self::Nil, Self::Object)
        } else {
            Self::Value(value.clone())
        }
    }
}

/// One property; `of` is the earlier row whose object has it, none for the host itself.
struct Prop {
    of: Option<usize>,
    name: StringName,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLayerWatch {
    props: Vec<Prop>,
    counted: Vec<StringName>,
    firsts: Vec<StringName>,
    seen: Vec<Seen>,
    /// The objects of the rows read so far this look, for the rows below them.
    objects: Vec<Option<Gd<Object>>>,
}

#[godot_api]
impl GSSimLayerWatch {
    #[constant]
    const API: i64 = 1;

    /// What to watch from here on: [param paths], properties from the host down (`game`, then `game.map`, each owner listed
    /// before what it owns), the size of each group of [param counted] and the first node of each of [param firsts].
    /// False, watching nothing, when a path's owner is not listed before it.
    #[func]
    fn watch(
        &mut self,
        paths: PackedStringArray,
        counted: PackedStringArray,
        firsts: PackedStringArray,
    ) -> bool {
        crate::calls::hit("GSSimLayerWatch.watch");
        self.props.clear();
        self.seen.clear();
        let groups =
            |names: &PackedStringArray| names.as_slice().iter().map(StringName::from).collect();
        self.counted = groups(&counted);
        self.firsts = groups(&firsts);
        let paths: Vec<String> = paths.as_slice().iter().map(GString::to_string).collect();
        for (i, path) in paths.iter().enumerate() {
            let (of, name) = match path.rsplit_once('.') {
                None => (None, path.as_str()),
                Some((owner, name)) => match paths[..i].iter().position(|p| p == owner) {
                    Some(at) => (Some(at), name),
                    None => {
                        self.props.clear();
                        return false;
                    }
                },
            };
            self.props.push(Prop {
                of,
                name: StringName::from(name),
            });
        }
        true
    }

    /// Whether anything watched on [param host] is another than at the last call; the first call is true. A property of
    /// nothing, or of a freed object, reads as null, and so does a group while the host is outside the tree.
    #[func]
    pub(crate) fn changed(&mut self, host: Gd<Node>) -> bool {
        crate::calls::hit("GSSimLayerWatch.changed");
        let rows = self.props.len() + self.counted.len() + self.firsts.len();
        let mut moved = self.seen.len() != rows;
        self.seen.resize_with(rows, Seen::default);
        self.objects.clear();
        for (prop, seen) in self.props.iter().zip(&mut self.seen) {
            let value = match prop.of {
                None => host.get(&prop.name),
                Some(at) => self.objects[at]
                    .as_ref()
                    .map_or_else(Variant::nil, |o| o.get(&prop.name)),
            };
            self.objects.push(value.try_to::<Gd<Object>>().ok());
            moved |= Self::note(seen, Seen::of(&value));
        }
        let mut tree = if host.is_inside_tree() {
            host.get_tree_or_null()
        } else {
            None
        };
        let (counts, firsts) = self.seen[self.props.len()..].split_at_mut(self.counted.len());
        for (group, seen) in self.counted.iter().zip(counts) {
            let count = tree.as_mut().map_or(Seen::Nil, |t| {
                Seen::Value(t.get_node_count_in_group(group).to_variant())
            });
            moved |= Self::note(seen, count);
        }
        for (group, seen) in self.firsts.iter().zip(firsts) {
            let first = tree
                .as_mut()
                .and_then(|t| t.get_first_node_in_group(group))
                .map_or(Seen::Nil, |n| Seen::Object(n.instance_id()));
            moved |= Self::note(seen, first);
        }
        // Held no longer than the look: a RefCounted layer the game lets go of must be freed.
        self.objects.clear();
        moved
    }
}

impl GSSimLayerWatch {
    fn note(seen: &mut Seen, now: Seen) -> bool {
        let moved = *seen != now;
        if moved {
            *seen = now;
        }
        moved
    }
}
