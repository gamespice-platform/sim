//! Fatal Contact's bodies following their side's body: who was judged for which side is held here.

use std::collections::HashMap;

use godot::prelude::*;

use super::{as_object, int, object};

/// The (team, team bodies' version) each body was last judged for.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTeamFollow {
    judged: HashMap<InstanceId, (i64, i64)>,
}

#[godot_api]
impl GSSimFcTeamFollow {
    /// Asks `follow_team_body` of every body whose side or team bodies changed since it was judged. True while one is
    /// left unjudged: a dead body is judged at its next life. A meshless one is due again when built.
    #[func]
    fn follow(&mut self, bodies: AnyArray, version: i64) -> bool {
        crate::calls::hit("GSSimFcTeamFollow.follow");
        let mut left = false;
        let mut kept = HashMap::with_capacity(bodies.len());
        for v in bodies.iter_shared() {
            let Some(mut body) = as_object(&v) else {
                continue;
            };
            let id = body.instance_id();
            let want = (int(&body.get("team")), version);
            if let Some(had) = self.judged.get(&id) {
                kept.insert(id, *had);
                if *had == want {
                    continue;
                }
            }
            if object(&body, "body_mesh").is_none() {
                continue;
            }
            if !body.call("is_alive", &[]).booleanize() {
                left = true;
                continue;
            }
            kept.insert(id, want);
            body.call("follow_team_body", &[]);
        }
        self.judged = kept;
        left
    }
}
