//! The scoreboard as a table: every record's counters, pushed when they change, and what a server asks of them every
//! tick answered from it (who is present, the best score, whether a limit is near) or rebuilt only after a change
//! (the score and side messages). `GSScoreboard`'s script walks stay the fallback and the specification.

use std::collections::HashMap;

/// One record. `session` is None for a key that is not a plain number: it never reaches a message.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rec {
    session: Option<i64>,
    team: i64,
    kills: i64,
    deaths: i64,
    assists: i64,
    score: i64,
    objectives: i64,
    present: bool,
    spectating: bool,
}

impl Rec {
    fn plays(&self) -> bool {
        self.present && !self.spectating
    }
}

/// The columns [`Table::put`] writes.
pub const TEAM: i64 = 0;
pub const KILLS: i64 = 1;
pub const DEATHS: i64 = 2;
pub const ASSISTS: i64 = 3;
pub const SCORE: i64 = 4;
pub const OBJECTIVES: i64 = 5;
pub const PRESENT: i64 = 6;
pub const SPECTATING: i64 = 7;

#[derive(Default)]
pub struct Table {
    recs: Vec<Option<Rec>>,
    free: Vec<usize>,
    by_session: HashMap<i64, usize>,
    /// Team scores in the order the script's dictionary holds them: the order they were first written.
    teams: Vec<(i64, i64)>,
    /// The sessions a message lists, in its order.
    seats: Vec<i64>,
    scores_rev: i64,
    sides_rev: i64,
    /// (best score, how many play), until a write.
    standing: Option<(i64, i64)>,
}

fn varint(out: &mut Vec<u8>, value: i64) {
    let mut v = value.max(0) as u64;
    while v > 0x7F {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn svarint(out: &mut Vec<u8>, value: i64) {
    varint(out, value.wrapping_shl(1) ^ (value >> 63));
}

impl Table {
    /// Adds a record with nothing counted, present and not spectating. Returns its handle.
    pub fn add(&mut self, key: &str) -> i64 {
        // "05" is a key of its own, not session 5.
        let session = key.parse::<i64>().ok().filter(|id| id.to_string() == key);
        let rec = Rec {
            session,
            present: true,
            ..Rec::default()
        };
        let at = match self.free.pop() {
            Some(at) => {
                self.recs[at] = Some(rec);
                at
            }
            None => {
                self.recs.push(Some(rec));
                self.recs.len() - 1
            }
        };
        if let Some(id) = session {
            self.by_session.insert(id, at);
        }
        self.touch();
        at as i64
    }

    /// Drops a record; its handle may be given out again.
    pub fn remove(&mut self, handle: i64) -> bool {
        let Some(rec) = self.slot(handle).and_then(Option::take) else {
            return false;
        };
        let at = handle as usize;
        if let Some(id) = rec.session
            && self.by_session.get(&id) == Some(&at)
        {
            self.by_session.remove(&id);
        }
        self.free.push(at);
        self.touch();
        true
    }

    /// Writes one column of a record. False for a handle or column there is not.
    pub fn put(&mut self, handle: i64, column: i64, value: i64) -> bool {
        let Some(rec) = self.slot(handle).and_then(Option::as_mut) else {
            return false;
        };
        match column {
            TEAM => rec.team = value,
            KILLS => rec.kills = value,
            DEATHS => rec.deaths = value,
            ASSISTS => rec.assists = value,
            SCORE => rec.score = value,
            OBJECTIVES => rec.objectives = value,
            PRESENT => rec.present = value != 0,
            SPECTATING => rec.spectating = value != 0,
            _ => return false,
        }
        match column {
            TEAM => self.sides_rev += 1,
            KILLS..=OBJECTIVES => self.scores_rev += 1,
            _ => {}
        }
        if matches!(column, SCORE | PRESENT | SPECTATING) {
            self.standing = None;
        }
        true
    }

    pub fn put_team(&mut self, team: i64, score: i64) {
        match self.teams.iter_mut().find(|t| t.0 == team) {
            Some(row) => row.1 = score,
            None => self.teams.push((team, score)),
        }
        self.scores_rev += 1;
    }

    pub fn clear_teams(&mut self) {
        self.teams.clear();
        self.scores_rev += 1;
    }

    /// Whom the messages list, in order.
    pub fn seat(&mut self, sessions: &[i64]) {
        self.seats = sessions.to_vec();
        self.scores_rev += 1;
        self.sides_rev += 1;
    }

    /// Changes whenever a score message may have.
    pub fn scores_rev(&self) -> i64 {
        self.scores_rev
    }

    /// Changes whenever a sides message may have.
    pub fn sides_rev(&self) -> i64 {
        self.sides_rev
    }

    /// The highest score of anybody playing, never below 0.
    pub fn best_score(&mut self) -> i64 {
        self.standing().0
    }

    /// How many are present and not spectating.
    pub fn present_count(&mut self) -> i64 {
        self.standing().1
    }

    pub fn count_on(&self, team: i64) -> i64 {
        let on = |r: &&Rec| r.plays() && r.team == team;
        self.recs.iter().flatten().filter(on).count() as i64
    }

    /// Whether any player or any team is at `limit`: false settles that no score limit is reached, under either rule.
    pub fn near(&mut self, limit: i64) -> bool {
        self.best_score() >= limit || self.teams.iter().any(|t| t.1 >= limit)
    }

    /// The score message: a count, each seated record's session, kills, deaths, assists, score and objectives, then a
    /// count and each team's id and score.
    pub fn score_body(&self) -> Vec<u8> {
        let rows: Vec<(i64, &Rec)> = self.seated().filter_map(|(id, r)| Some((id, r?))).collect();
        let mut out = Vec::with_capacity(4 + rows.len() * 9 + self.teams.len() * 4);
        varint(&mut out, rows.len() as i64);
        for (id, r) in rows {
            varint(&mut out, id);
            varint(&mut out, r.kills);
            varint(&mut out, r.deaths);
            varint(&mut out, r.assists);
            svarint(&mut out, r.score);
            varint(&mut out, r.objectives);
        }
        varint(&mut out, self.teams.len() as i64);
        for &(team, score) in &self.teams {
            varint(&mut out, team);
            svarint(&mut out, score);
        }
        out
    }

    /// The sides message: `id:team` for everybody seated, joined by `;`. Somebody with no record is on side 0.
    pub fn sides_text(&self) -> String {
        let one = |(id, r): (i64, Option<&Rec>)| format!("{id}:{}", r.map_or(0, |r| r.team));
        self.seated().map(one).collect::<Vec<_>>().join(";")
    }

    fn seated(&self) -> impl Iterator<Item = (i64, Option<&Rec>)> {
        self.seats.iter().map(|&id| {
            let at = self.by_session.get(&id);
            (id, at.and_then(|&at| self.recs[at].as_ref()))
        })
    }

    fn slot(&mut self, handle: i64) -> Option<&mut Option<Rec>> {
        self.recs.get_mut(usize::try_from(handle).ok()?)
    }

    fn touch(&mut self) {
        self.scores_rev += 1;
        self.sides_rev += 1;
        self.standing = None;
    }

    fn standing(&mut self) -> (i64, i64) {
        if let Some(known) = self.standing {
            return known;
        }
        let mut now = (0, 0);
        for rec in self.recs.iter().flatten().filter(|r| r.plays()) {
            now = (now.0.max(rec.score), now.1 + 1);
        }
        self.standing = Some(now);
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standing_follows_every_write() {
        let mut t = Table::default();
        assert_eq!((t.best_score(), t.present_count()), (0, 0));
        let a = t.add("1");
        let b = t.add("2");
        t.put(a, SCORE, -3);
        assert_eq!((t.best_score(), t.present_count()), (0, 2));
        t.put(b, SCORE, 9);
        t.put(b, TEAM, 2);
        assert_eq!((t.best_score(), t.count_on(2)), (9, 1));
        t.put(b, SPECTATING, 1);
        assert_eq!(
            (t.best_score(), t.present_count(), t.count_on(2)),
            (0, 1, 0)
        );
        t.put(b, SPECTATING, 0);
        t.put(b, PRESENT, 0);
        assert_eq!(t.present_count(), 1);
        assert!(t.remove(a) && !t.remove(a));
        assert_eq!(t.present_count(), 0);
        assert!(!t.put(a, SCORE, 1) && !t.put(-1, SCORE, 1) && !t.put(b, 99, 1));
    }

    #[test]
    fn near_is_any_player_or_team() {
        let mut t = Table::default();
        let a = t.add("1");
        assert!(!t.near(5));
        t.put(a, SCORE, 5);
        assert!(t.near(5));
        t.put(a, SCORE, 4);
        t.put_team(2, 5);
        assert!(t.near(5));
        t.clear_teams();
        assert!(!t.near(5));
    }

    #[test]
    fn messages_list_the_seats_in_order() {
        let mut t = Table::default();
        let b = t.add("300");
        t.add("bob");
        let a = t.add("7");
        t.put(a, KILLS, 200);
        t.put(a, SCORE, -2);
        t.put(b, TEAM, 1);
        t.put(b, OBJECTIVES, 3);
        t.put_team(2, 10);
        t.put_team(1, -1);
        // 9 has no record: on side 0 in the text, not in the scores.
        t.seat(&[7, 9, 300]);
        assert_eq!(t.sides_text(), "7:0;9:0;300:1");
        let want = [
            2, 7, 0xC8, 0x01, 0, 0, 3, 0, // 7
            0xAC, 0x02, 0, 0, 0, 0, 3, // 300
            2, 2, 20, 1, 1,
        ];
        assert_eq!(t.score_body(), want);
    }

    #[test]
    fn revisions_move_with_what_the_message_shows() {
        let mut t = Table::default();
        let a = t.add("1");
        let (s, d) = (t.scores_rev(), t.sides_rev());
        t.put(a, PRESENT, 0);
        assert_eq!((t.scores_rev(), t.sides_rev()), (s, d));
        t.put(a, TEAM, 1);
        assert!(t.scores_rev() == s && t.sides_rev() > d);
        t.put(a, KILLS, 1);
        assert!(t.scores_rev() > s);
    }

    #[test]
    fn a_reused_handle_and_an_odd_key() {
        let mut t = Table::default();
        let a = t.add("5");
        t.put(a, TEAM, 3);
        t.seat(&[5]);
        t.remove(a);
        assert_eq!(t.sides_text(), "5:0");
        assert_eq!(t.add("05"), a);
        assert_eq!(t.sides_text(), "5:0");
        assert_eq!(t.score_body(), [0, 0]);
    }
}
