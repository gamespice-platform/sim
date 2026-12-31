//! Who wears the team-mate glow (fc_body_glow.gd): judged when the viewer, their side or a switch moves, or a body was
//! built or changed side. The script's `dress` puts the overlay on and takes it off.

use godot::prelude::*;
mod material;

use super::{as_object, int};

/// Fatal Contact's team glow judge. `rules` is fc_name_tag_rules.gd, `glow` is fc_body_glow.gd.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcGlow {
    judged: Option<Vector3i>,
    /// fc_body_glow.gd, told by `hold`.
    script: Option<Gd<Object>>,
}

#[godot_api]
impl GSSimFcGlow {
    /// The script whose `dress` the calls after this use.
    #[func]
    pub(crate) fn hold(&mut self, glow: Gd<Object>) {
        crate::calls::hit("GSSimFcGlow.hold");
        self.script = Some(glow);
    }

    /// [method sync] with the held script.
    #[func]
    fn sync_body(&self, rules: Gd<Object>, body: Gd<Object>, drawn: bool) {
        crate::calls::hit("GSSimFcGlow.sync_body");
        if self.script.is_some() {
            judge(&rules, body, drawn);
        }
    }

    /// [method sync_team] with the held script.
    #[func]
    pub(crate) fn sweep(
        &mut self,
        rules: Gd<Object>,
        state: Gd<Object>,
        bodies: Variant,
        lod: Variant,
        drawn: bool,
    ) {
        crate::calls::hit("GSSimFcGlow.sweep");
        if let Some(glow) = self.script.clone() {
            self.sync_team(glow, rules, state, bodies, lod, drawn);
        }
    }

    /// One body judged now: its see-through flag, and its overlay when `drawn`.
    #[func]
    fn sync(&self, glow: Gd<Object>, rules: Gd<Object>, body: Gd<Object>, drawn: bool) {
        crate::calls::hit("GSSimFcGlow.sync");
        judge(&rules, body, drawn);
    }

    /// Every body, only when something the answer depends on moved.
    #[func]
    fn sync_team(
        &mut self,
        glow: Gd<Object>,
        rules: Gd<Object>,
        mut state: Gd<Object>,
        bodies: Variant,
        lod: Variant,
        drawn: bool,
    ) {
        crate::calls::hit("GSSimFcGlow.sync_team");
        let on = |client: &str, server: &str| {
            rules.get(client).booleanize() && rules.get(server).booleanize()
        };
        let lod = as_object(&lod);
        let flags = i32::from(on("client_highlight", "server_highlight"))
            | (i32::from(on("client_through_walls", "server_through_walls")) << 1)
            | (i32::from(lod.is_some()) << 2);
        let judged = Vector3i::new(
            int(&rules.get("viewer_id")) as i32,
            int(&rules.get("viewer_team")) as i32,
            flags,
        );
        if self.judged == Some(judged) && !state.get("glow_dirty").booleanize() {
            return;
        }
        self.judged = Some(judged);
        state.set("glow_dirty", &false.to_variant());
        let mut through = PackedInt64Array::new();
        let Ok(bodies) = bodies.try_to::<godot::builtin::AnyArray>() else {
            return;
        };
        for item in bodies.iter_shared() {
            let Some(body) = as_object(&item) else {
                continue;
            };
            judge(&rules, body.clone(), drawn);
            if body.get("see_through").booleanize() {
                through.push(body.instance_id().to_i64());
            }
        }
        // An older library's lod has no list; its own occluder test then drops a team-mate behind a wall.
        #[cfg(feature = "present")]
        if let Some(mut lod) =
            lod.and_then(|l| l.try_cast::<crate::present::GSSimPresentLod>().ok())
        {
            lod.bind_mut().set_always_shown(through);
        }
    }
}

fn judge(rules: &Gd<Object>, mut body: Gd<Object>, drawn: bool) {
    let team = int(&rules.get("viewer_team"));
    let mate = team > 0
        && int(&body.get("player_id")) != int(&rules.get("viewer_id"))
        && int(&body.get("team")) == team;
    let through = mate
        && rules.get("client_through_walls").booleanize()
        && rules.get("server_through_walls").booleanize();
    body.set("see_through", &through.to_variant());
    if body.get("body_mesh").is_nil() || !drawn {
        return;
    }
    let wears = mate
        && rules.get("client_highlight").booleanize()
        && rules.get("server_highlight").booleanize()
        && !body.get("_fell").booleanize()
        && body
            .get("_broken")
            .to::<godot::builtin::AnyArray>()
            .is_empty()
        && !body.get("_severed").booleanize();
    material::dress(&mut body, wears);
}

pub(crate) fn refresh(body: &Gd<Object>, on: bool) {
    if !on {
        material::dress(&mut body.clone(), false);
    } else if let Ok(rules) = try_load::<godot::classes::Script>("res://game/fc_name_tag_rules.gd")
    {
        judge(&rules.upcast(), body.clone(), true);
    }
}
