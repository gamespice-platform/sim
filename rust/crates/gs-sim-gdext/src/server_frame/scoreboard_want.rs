//! The client's asks for the scoreboard. A script override of `send_kind` is honoured.
use super::packets::{GSSimServerClientLink, reply};
use godot::prelude::*;

/// Tells the server the board opened or closed, or asks for one board. False when it was not sent.
pub(crate) fn want(link: &mut Gd<Object>, open: bool, once: bool) -> bool {
    if !link.get("_connected").booleanize() {
        return false;
    }
    let mut payload = vdict! {"open"=>open,"paged"=>true};
    if once {
        payload.set("once", true);
    }
    reply(link, &StringName::from("scoreboard.want"), payload, 0)
}

#[godot_api(secondary)]
impl GSSimServerClientLink {
    /// Tells the server this client's scoreboard opened or closed. While it is open the server
    /// sends the roster twice a second; closed, nothing: a board nobody holds costs nothing.
    /// False when it was not sent (not connected, or a server that predates the kind).
    #[func(gd_self)]
    fn want_scoreboard(this: Gd<Self>, open: bool) -> bool {
        let mut link = this.upcast::<Object>();
        link.set("_scoreboard_held", &open.to_variant());
        want(&mut link, open, false)
    }
    /// Asks for ONE board, leaving a held board held; a client's block list (GameSpice Chat's `sm`)
    /// uses it to learn who is here. The held state goes along, so a server that predates `once`
    /// reads "no change" instead of a close. False when not sent.
    #[func(gd_self)]
    fn request_scoreboard(this: Gd<Self>) -> bool {
        let mut link = this.upcast::<Object>();
        let held = link.get("_scoreboard_held").booleanize();
        want(&mut link, held, true)
    }
}
