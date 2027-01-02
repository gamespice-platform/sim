//! Airdrift's columns on the Tab board: a runner's style, their best time on this map and its rank. GameSpice Server
//! asks for them per row, and the offline board asks for all its rows at once.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::any_dict;
use crate::game_frame::{float, obj};
use crate::net_glue::int;

type Obj = Gd<Object>;

/// A function takes the game as a Variant: a server outlives a game, and one that is gone has no columns.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftBoard {}

#[godot_api]
impl GSSimAirdriftBoard {
    /// The server's `scoreboard_fields`, its game bound behind the session.
    #[func]
    fn row(&self, session: Obj, game: Variant) -> VarDictionary {
        crate::calls::hit("GSSimAirdriftBoard.row");
        let Ok(game) = game.try_to::<Obj>() else {
            return VarDictionary::new();
        };
        let id = StringName::from(&format!("u{}", int(&session.get("userid"))));
        columns(&game, &id.to_variant())
    }

    /// The columns of the player [param id] names, from the standing the game last worked out: no store is read.
    #[func]
    fn fields(&self, game: Variant, id: StringName) -> VarDictionary {
        crate::calls::hit("GSSimAirdriftBoard.fields");
        game.try_to::<Obj>()
            .map(|game| columns(&game, &id.to_variant()))
            .unwrap_or_default()
    }

    /// Every player as a row of the board a client draws from its own world. [param you] has been here
    /// [param seconds]; nobody else's time or ping is known.
    #[func]
    fn rows(&self, game: Variant, you: Variant, seconds: i64) -> VarArray {
        crate::calls::hit("GSSimAirdriftBoard.rows");
        let mut rows = VarArray::new();
        let Ok(game) = game.try_to::<Obj>() else {
            return rows;
        };
        let Some(players) = table(&game, "players") else {
            return rows;
        };
        let judged = game.get("authoritative").booleanize();
        let you = you.try_to::<Obj>().ok().map(|you| you.instance_id());
        for (id, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            let mut row = if judged {
                columns(&game, &id)
            } else {
                VarDictionary::new()
            };
            let own = you == Some(player.instance_id());
            row.set("id", &id.stringify().to_variant());
            row.set("name", &player.get("display_name"));
            row.set("seconds", if own { seconds } else { -1 });
            row.set("ping", -1_i64);
            row.set("you", own);
            row.set("bot", obj(&player, "replay").is_some());
            rows.push(&row.to_variant());
        }
        rows
    }
}

fn table(game: &Obj, name: &str) -> Option<AnyDictionary> {
    game.get(name).try_to().ok()
}

fn columns(game: &Obj, id: &Variant) -> VarDictionary {
    let player = table(game, "players")
        .and_then(|all| all.get(id))
        .and_then(|player| player.try_to::<Obj>().ok());
    let standing = table(game, "_standings")
        .and_then(|all| all.get(id))
        .map(|standing| any_dict::element(&standing))
        .unwrap_or_default();
    let style = player
        .as_ref()
        .and_then(|player| obj(player, "timer_style"))
        .map_or_else(
            || GString::new().to_variant(),
            |style| style.get("display_name"),
        );
    let best = standing.get("pb").map_or(0.0, |pb| float(&pb));
    let count = |key: &str| standing.get(key).map_or(0, |n| int(&n));
    let mut out = VarDictionary::new();
    out.set("style", &style);
    out.set("best", if best > 0.0 { best } else { -1.0 });
    out.set("rank", count("rank"));
    out.set("of", count("total"));
    out.set(
        "ghost",
        player.is_some_and(|player| obj(&player, "replay").is_some()),
    );
    out
}
