//! The scoped identity a stats board files a seat under, asked for every row of every scoreboard sent.

use crate::game_frame::obj;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = Object, no_init)]
pub struct GSSimBoardKey;

#[godot_api]
impl GSSimBoardKey {
    /// `GSGameStatsFeed.player_key_fn` with the server's instance id bound: the platform module's key for this seat,
    /// or `local:<userid>` without one. Empty when there is no server or no session.
    #[func]
    fn platform_key(session: Variant, server: i64) -> GString {
        crate::calls::hit("GSSimBoardKey.platform_key");
        let server = InstanceId::try_from_i64(server)
            .and_then(|id| Gd::<Object>::try_from_instance_id(id).ok());
        let (Some(server), Ok(session)) = (server, session.try_to::<Gd<Object>>()) else {
            return GString::new();
        };
        let userid = session.get("userid");
        let platform = obj(&server, "modules")
            .and_then(|host| host.get("_modules").try_to::<VarDictionary>().ok())
            .and_then(|modules| modules.get("platform"))
            .and_then(|module| module.try_to::<Gd<Object>>().ok());
        if let Some(mut platform) = platform
            && platform.has_method("key_for_userid")
        {
            let key = platform.call("key_for_userid", std::slice::from_ref(&userid));
            if !key.is_nil() && !key.stringify().is_empty() {
                return key.stringify();
            }
        }
        GString::from(&format!(
            "local:{}",
            userid.try_to::<i64>().unwrap_or_default()
        ))
    }
}
