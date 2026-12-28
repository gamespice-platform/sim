//! The bodies behind a weapon view's cached lookups and per-event steps. A game still overrides the script method; the stock one is this.

use godot::classes::{Node, Timer};
use godot::prelude::*;

fn float(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to::<f64>().unwrap_or(0.0)
}

fn int(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or(0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponViewHooks {}

#[godot_api]
impl GSSimWeaponViewHooks {
    /// `AwAdsRules.value_for`: a key's effective value, resolved once per revision and weapon.
    #[func]
    fn value_for(mut rules: Gd<Object>, id: StringName, key: GString) -> Variant {
        crate::calls::hit("GSSimWeaponViewHooks.value_for");
        let args = [id.to_variant(), key.to_variant()];
        if !rules.get("cache_values").booleanize() {
            return rules.call("_value_now", &args);
        }
        let revision = int(&rules, "revision");
        let mut cache = rules.get("_cache");
        if int(&rules, "_cache_rev") != revision {
            cache.call("clear", &[]);
            for name in ["_wall_cache", "_aim_rows", "_view_rows"] {
                rules.get(name).call("clear", &[]);
            }
            rules.set("_cache_rev", &revision.to_variant());
        }
        let mut row = cache.call(
            "get_or_add",
            &[args[0].clone(), VarDictionary::new().to_variant()],
        );
        if row.call("has", &[args[1].clone()]).booleanize() {
            return row.call("get", &[args[1].clone()]);
        }
        let value = rules.call("_value_now", &args);
        row.call("set", &[args[1].clone(), value.clone()]);
        value
    }

    /// `AwAdsRules.view_row_for`: `[[aim time, sway, scope fade start], strafe]`, kept per revision and weapon.
    #[func]
    fn view_row(mut rules: Gd<Object>, id: StringName) -> Variant {
        crate::calls::hit("GSSimWeaponViewHooks.view_row");
        let key = id.to_variant();
        let cached = rules.get("cache_values").booleanize();
        let mut rows = rules.get("_view_rows");
        if cached
            && int(&rules, "_cache_rev") == int(&rules, "revision")
            && rows.call("has", std::slice::from_ref(&key)).booleanize()
        {
            return rows.call("get", &[key]);
        }
        let aim = rules.call("aim_time_for", &[key.clone(), 0.0.to_variant()]);
        let sway = rules.call("sway_for", std::slice::from_ref(&key));
        let fade = rules.call("scope_fade_start_for", std::slice::from_ref(&key));
        let numbers: Vec<f64> = [aim, sway, fade]
            .iter()
            .map(|v| v.try_to::<f64>().unwrap_or(0.0))
            .collect();
        let mut out = VarArray::new();
        out.push(&PackedFloat64Array::from(numbers.as_slice()).to_variant());
        out.push(&rules.call("strafe_for", std::slice::from_ref(&key)));
        let out = out.to_variant();
        if cached {
            rows.call("set", &[key, out.clone()]);
        }
        out
    }

    /// The ocular row `GSSimViewAim` reads: centre, radius and the lens circle's share; empty without an ocular.
    #[func]
    fn ocular_row(memo: VarArray, style: VarDictionary, circle: f64) -> VarArray {
        crate::calls::hit("GSSimWeaponViewHooks.ocular_row");
        let mut out = VarArray::new();
        if memo.is_empty() {
            return out;
        }
        out.push(&memo.at(0));
        out.push(&memo.at(1).try_to::<f64>().unwrap_or(0.0).to_variant());
        let share = style
            .get("lens_circle")
            .and_then(|v| v.try_to::<f64>().ok())
            .unwrap_or(circle);
        out.push(&share.to_variant());
        out
    }

    /// `AwSharedMeshPool._arm`: makes the trim clock once and runs it while trimming is on.
    #[func]
    fn arm_trim(mut pool: Gd<Node>) {
        crate::calls::hit("GSSimWeaponViewHooks.arm_trim");
        if !pool.is_inside_tree() {
            return;
        }
        let mut clock = match pool.get("_clock").try_to::<Gd<Timer>>() {
            Ok(clock) => clock,
            Err(_) => {
                let mut made = Timer::new_alloc();
                made.connect("timeout", &Callable::from_object_method(&pool, "trim"));
                pool.add_child(&made);
                pool.set("_clock", &made.to_variant());
                made
            }
        };
        let seconds = pool.get("trim_secs").try_to::<f64>().unwrap_or(0.0);
        if seconds > 0.0 {
            clock.call("start", &[seconds.to_variant()]);
        } else {
            clock.stop();
        }
    }

    /// `AwShotFx._launch_waiting`: lets every due case out of the port where the gun is now. True when one left.
    #[func]
    fn launch_waiting(mut fx: Gd<Object>) -> bool {
        crate::calls::hit("GSSimWeaponViewHooks.launch_waiting");
        let waited = float(&fx, "_waited");
        if waited < float(&fx, "_next_due") {
            return false;
        }
        let mut next = f64::INFINITY;
        let Ok(mut waiting) = fx.get("_waiting").try_to::<Array<VarDictionary>>() else {
            return false;
        };
        let Ok(mut shells) = fx.get("_shells").try_to::<Array<VarDictionary>>() else {
            return false;
        };
        let mut native = fx.get("_native_shells");
        let mut launched = false;
        let mut write = 0;
        for read in 0..waiting.len() {
            let held = waiting.at(read);
            let due = held
                .get("due")
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or(0.0);
            if due > waited {
                next = next.min(due);
                waiting.set(write, &held);
                write += 1;
                continue;
            }
            let Some(mut shell) = held
                .get("shell")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let Some(node) = shell.get("node").and_then(|v| v.try_to::<Gd<Node>>().ok()) else {
                continue;
            };
            let mut port = Transform3D::new(Basis::IDENTITY, Vector3::INF);
            if let Some(follow) = held.get("follow").and_then(|v| v.try_to::<Callable>().ok())
                && follow.is_valid()
            {
                port = follow.call(&[]).try_to().unwrap_or(port);
            }
            if !port.origin.is_finite() || native.is_nil() {
                fx.call("_retire_shell", &[node.to_variant()]);
                continue;
            }
            let turned = port.basis.orthonormalized();
            let velocity = held
                .get("vel")
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default();
            shell.set("pos", port.origin);
            shell.set("vel", turned * velocity);
            shell.set("basis", turned);
            shell.set("delay", 0.0);
            shells.push(&shell);
            let row = [
                "node",
                "pos",
                "vel",
                "gravity",
                "spin",
                "basis",
                "delay",
                "drawn",
                "life_size",
            ]
            .map(|key| shell.get(key).unwrap_or_default());
            native.call("push", &row);
            launched = true;
        }
        waiting
            .to_variant()
            .call("resize", &[(write as i64).to_variant()]);
        fx.set("_next_due", &next.to_variant());
        launched
    }
}
