//! Matchmaking pass. Sort anchors by age, search eligible parties by rating
//! distance and count every candidate against the playlist's search budget.
use super::{Obj, Stock, num, obj, whole};
use crate::game_frame::float;
use godot::classes::Time;
use godot::prelude::*;
use std::collections::HashSet;

static MAKER: Stock = Stock::new(
    "gs_matchmaker.gd",
    &["run_pass", "_now", "_finish"],
);
static QUEUE: Stock = Stock::new("gs_mm_queue.gd", &["form", "ordered", "remove"]);
static PLAYLIST: Stock = Stock::new(
    "gs_mm_playlist.gd",
    &[
        "players_per_match",
        "window_after",
        "latency_after",
        "quality_after",
    ],
);
static TICKET: Stock = Stock::new(
    "gs_mm_ticket.gd",
    &[
        "size",
        "member_ids",
        "ratings",
        "matching_rating",
        "deviation",
        "waited",
    ],
);

struct Ticket {
    raw: Obj,
    id: GString,
    age: f64,
    wait: f64,
    size: usize,
    rating: f64,
    deviation: f64,
    latency: VarDictionary,
    cap: f64,
}

impl Ticket {
    /// Reads one waiting ticket once. A hook its class or the playlist's overrides is asked instead.
    fn read(mut raw: Obj, pl: &mut Obj, now: f64) -> Self {
        let own = TICKET.own(&raw);
        let age = num(&raw, "enqueued_at");
        let wait = if own & 32 != 0 {
            float(&raw.call("waited", vslice![now]))
        } else {
            (now - age).max(0.0)
        };
        let members = raw.get("members").to::<VarArray>();
        let size = if own & 1 != 0 {
            raw.call("size", &[]).to::<i64>().max(0) as usize
        } else {
            members.len()
        };
        let ratings: Vec<Obj> = if own & 4 != 0 {
            raw.call("ratings", &[])
                .to::<VarArray>()
                .iter_shared()
                .map(|v| v.to())
                .collect()
        } else {
            members
                .iter_shared()
                .map(|v| v.to::<VarDictionary>().at("rating").to())
                .collect()
        };
        let mut total = 0.0;
        let mut best = f64::NEG_INFINITY;
        let mut deviation = 0.0f64;
        for rating in &ratings {
            let skill = num(rating, "rating");
            total += skill;
            best = best.max(skill);
            deviation = deviation.max(num(rating, "deviation"));
        }
        if own & 16 != 0 {
            deviation = float(&raw.call("deviation", &[]));
        }
        let mean = total / size.max(1) as f64;
        let blend = num(pl, "party_skill_blend");
        let bonus = num(pl, "premade_bonus");
        let rating = if own & 8 != 0 {
            float(&raw.call("matching_rating", vslice![blend, bonus]))
        } else if ratings.is_empty() {
            1500.0
        } else {
            mean + (best - mean) * blend.clamp(0.0, 1.0) + bonus * (size as f64 - 1.0)
        };
        let cap = if PLAYLIST.own(pl) & 4 != 0 {
            float(&pl.call("latency_after", vslice![wait]))
        } else {
            (num(pl, "max_latency_ms") + num(pl, "latency_growth") * wait)
                .min(num(pl, "max_latency_cap_ms"))
        };
        Self {
            id: raw.get("id").to(),
            latency: raw.get("latencies").to(),
            raw,
            age,
            wait,
            size,
            rating,
            deviation,
            cap,
        }
    }

    fn players(&self) -> Vec<GString> {
        if TICKET.own(&self.raw) & 2 != 0 {
            let ids = self.raw.clone().call("member_ids", &[]);
            return ids.to::<PackedStringArray>().to_vec();
        }
        self.raw
            .get("members")
            .to::<VarArray>()
            .iter_shared()
            .map(|m| m.to::<VarDictionary>().at("id").stringify())
            .collect()
    }
}

fn spread(sides: &[Vec<usize>], strengths: &[f64]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for side in sides {
        let value = side.iter().fold(0.0, |sum, &i| sum + strengths[i]);
        lo = lo.min(value);
        hi = hi.max(value);
    }
    hi - lo
}

/// `GSMmBalance.split`: whole tickets into sides, exhaustive for two sides up to `limit` tickets, else greedy plus swaps.
fn split(
    sizes: &[usize],
    strengths: &[f64],
    teams: usize,
    capacity: usize,
    limit: i64,
) -> Option<Vec<Vec<usize>>> {
    let n = sizes.len();
    if sizes.iter().sum::<usize>() != teams * capacity {
        return None;
    }
    if teams == 2 && n <= 63 && (limit <= 0 || n <= limit as usize) {
        let total = strengths.iter().fold(0.0, |sum, s| sum + s);
        let mut gap = f64::INFINITY;
        let mut best = None;
        for mask in (0..1u64 << n).step_by(2) {
            let mut size = 0;
            let mut power = 0.0;
            for i in 0..n {
                if mask & (1 << i) == 0 {
                    size += sizes[i];
                    power += strengths[i];
                }
            }
            let diff = (power - (total - power)).abs();
            if size == capacity && diff < gap {
                gap = diff;
                best = Some(mask);
            }
        }
        let mask = best?;
        let mut out = vec![Vec::new(), Vec::new()];
        for i in 0..n {
            out[((mask >> i) & 1) as usize].push(i);
        }
        return Some(out);
    }
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by(|&a, &b| {
        sizes[b]
            .cmp(&sizes[a])
            .then_with(|| strengths[b].total_cmp(&strengths[a]))
    });
    let mut sides = vec![Vec::new(); teams];
    let mut fill = vec![0; teams];
    let mut power = vec![0.0; teams];
    for i in order {
        let target = (0..teams)
            .filter(|&s| fill[s] + sizes[i] <= capacity)
            .min_by(|&a, &b| f64::total_cmp(&power[a], &power[b]))?;
        sides[target].push(i);
        fill[target] += sizes[i];
        power[target] += strengths[i];
    }
    for _ in 0..64 {
        let mut better = false;
        let mut before = spread(&sides, strengths);
        for a in 0..teams {
            for b in a + 1..teams {
                for i in 0..sides[a].len() {
                    for j in 0..sides[b].len() {
                        let x = sides[a][i];
                        let y = sides[b][j];
                        if sizes[x] != sizes[y] {
                            continue;
                        }
                        sides[a][i] = y;
                        sides[b][j] = x;
                        let after = spread(&sides, strengths);
                        if after + 0.0001 < before {
                            better = true;
                            before = after;
                        } else {
                            sides[a][i] = x;
                            sides[b][j] = y;
                        }
                    }
                }
            }
        }
        if !better {
            break;
        }
    }
    Some(sides)
}
fn chance(a: (f64, f64), b: (f64, f64)) -> f64 {
    const SCALE: f64 = 173.7178;
    let phi = ((a.1 / SCALE).powi(2) + (b.1 / SCALE).powi(2)).sqrt();
    let g = 1.0 / (1.0 + 3.0 * phi * phi / std::f64::consts::PI.powi(2)).sqrt();
    1.0 / (1.0 + (-g * (a.0 - b.0) / SCALE).exp())
}

struct Search {
    teams: usize,
    capacity: usize,
    need: usize,
    limit: i64,
    minimum: f64,
    budget: i64,
}

struct Split {
    sides: Vec<Vec<usize>>,
    quality: f64,
    win: f64,
}

impl Search {
    fn balance(&self, chosen: &[&Ticket]) -> Option<Split> {
        let sizes: Vec<_> = chosen.iter().map(|t| t.size).collect();
        let strengths: Vec<_> = chosen.iter().map(|t| t.rating * t.size as f64).collect();
        let sides = split(&sizes, &strengths, self.teams, self.capacity, self.limit)?;
        let means: Vec<_> = sides
            .iter()
            .map(|side| {
                let mut sum = 0.0;
                let mut deviation = 0.0;
                let mut count = 0;
                for &i in side {
                    let t = chosen[i];
                    sum += t.rating * t.size as f64;
                    deviation += t.deviation * t.deviation * t.size as f64;
                    count += t.size;
                }
                let count = count.max(1) as f64;
                (sum / count, (deviation / count).sqrt())
            })
            .collect();
        let mut hi = *means.first()?;
        let mut lo = hi;
        for &m in &means {
            if m.0 > hi.0 {
                hi = m;
            }
            if m.0 < lo.0 {
                lo = m;
            }
        }
        let quality = 1.0 - 2.0 * (chance(hi, lo) - 0.5).abs();
        if quality < self.minimum {
            return None;
        }
        let win = if means.len() == 2 {
            chance(means[0], means[1])
        } else {
            -1.0
        };
        Some(Split {
            sides,
            quality,
            win,
        })
    }
    fn search<'a>(
        &mut self,
        pool: &[&'a Ticket],
        chosen: &mut Vec<&'a Ticket>,
        count: usize,
    ) -> Option<Split> {
        let need = self.need;
        if count == need {
            return self.balance(chosen);
        }
        for (i, t) in pool.iter().enumerate() {
            if self.budget > 0 {
                self.budget -= 1;
            }
            if self.budget == 0 {
                return None;
            }
            if count + t.size > need {
                continue;
            }
            chosen.push(t);
            if let Some(s) = self.search(&pool[i + 1..], chosen, count + t.size) {
                return Some(s);
            }
            chosen.pop();
        }
        None
    }
}

fn candidate<'a>(
    queue: &mut Obj,
    pl: &mut Obj,
    anchor: &'a Ticket,
    order: &'a [Ticket],
    used: &HashSet<String>,
    now: f64,
) -> Option<(Obj, Vec<&'a Ticket>)> {
    let own = PLAYLIST.own(pl);
    let wait = anchor.wait;
    let window = if own & 2 != 0 {
        float(&pl.call("window_after", vslice![wait]))
    } else {
        (num(pl, "skill_window") + num(pl, "skill_window_growth") * wait)
            .min(num(pl, "skill_window_max"))
    };
    let minimum = if own & 8 != 0 {
        float(&pl.call("quality_after", vslice![wait]))
    } else {
        (num(pl, "min_quality") - num(pl, "min_quality_decay") * wait).max(0.0)
    };
    let teams = whole(pl, "teams").max(0) as usize;
    let capacity = whole(pl, "team_size").max(0) as usize;
    let need = if own & 1 != 0 {
        pl.call("players_per_match", &[]).to::<i64>().max(0) as usize
    } else {
        teams * capacity
    };
    let mut regions: Vec<_> = anchor
        .latency
        .iter_shared()
        .filter_map(|(region, value)| {
            let delay = float(&value);
            (delay <= anchor.cap).then(|| (region.stringify(), delay))
        })
        .collect();
    regions.sort_by(|a, b| {
        a.1.total_cmp(&b.1)
            .then_with(|| a.0.to_string().cmp(&b.0.to_string()))
    });
    for (region, _) in regions {
        let mut pool: Vec<_> = order
            .iter()
            .filter(|t| {
                t.id != anchor.id
                    && !used.contains(&t.id.to_string())
                    && t.latency
                        .get(&region)
                        .is_some_and(|delay| float(&delay) <= t.cap)
                    && (t.rating - anchor.rating).abs() <= window
            })
            .collect();
        pool.sort_by(|a, b| {
            (a.rating - anchor.rating)
                .abs()
                .total_cmp(&(b.rating - anchor.rating).abs())
        });
        let mut chosen = vec![anchor];
        let mut search = Search {
            teams,
            capacity,
            need,
            limit: whole(pl, "exhaustive_limit"),
            minimum,
            budget: whole(pl, "search_budget"),
        };
        if search.budget == 0 {
            search.budget = -1;
        }
        let Some(split) = search.search(&pool, &mut chosen, anchor.size) else {
            if search.budget == 0 {
                let budget_exhausted = (whole(queue, "budget_exhausted") + 1).to_variant();
                queue.set(
                    "budget_exhausted",
                    &budget_exhausted,
                );
            }
            continue;
        };
        let mut made = obj(queue, "_MM_MATCH")?.call("new", &[]).to::<Obj>();
        let mut sides = VarArray::new();
        let mut ids = Vec::new();
        let mut longest = 0.0f64;
        for side in split.sides {
            let mut tickets = VarArray::new();
            for index in side {
                let t = chosen[index];
                tickets.push(&t.raw.to_variant());
                ids.push(t.id.to_string());
                longest = longest.max(t.wait);
            }
            sides.push(&tickets.to_variant());
        }
        let text = GString::from(&format!(
            "{}@{}",
            ids.join(","),
            now.to_variant().stringify()
        ));
        let hash = text.to_variant().call("sha256_text", &[]);
        made.set("id", &hash.call("substr", vslice![0i64, 16i64]));
        made.set("sides", &sides.to_variant());
        made.set("playlist", &pl.get("id"));
        made.set("region", &region.to_variant());
        made.set("window", &window.to_variant());
        made.set("formed_at", &now.to_variant());
        made.set("longest_wait", &longest.to_variant());
        made.set("quality", &split.quality.to_variant());
        made.set("win_chance", &split.win.to_variant());
        return Some((made, chosen));
    }
    None
}
/// `GSMmQueue.form` unless the queue's class overrides it.
fn formed(queue: &mut Obj, now: f64) -> Vec<Obj> {
    if QUEUE.own(queue) & 1 == 0 {
        return stock_form(queue, now);
    }
    let made = queue.call("form", vslice![now]).to::<VarArray>();
    made.iter_shared().filter_map(|v| v.try_to().ok()).collect()
}

/// The body of `GSMmQueue.form`. It never asks the script's `form`, so an override may call `super.form()`.
pub(super) fn stock_form(queue: &mut Obj, now: f64) -> Vec<Obj> {
    let Some(mut pl) = obj(queue, "playlist") else {
        return Vec::new();
    };
    let mut tickets = queue.get("_tickets").to::<VarDictionary>();
    if tickets.is_empty() {
        return Vec::new();
    }
    let mut players = queue.get("_players").to::<VarDictionary>();
    let own = QUEUE.own(queue);
    let source = if own & 2 != 0 {
        queue.call("ordered", &[]).to::<VarArray>()
    } else {
        tickets.values_array()
    };
    let mut order: Vec<_> = source
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .map(|raw| Ticket::read(raw, &mut pl, now))
        .collect();
    if own & 2 == 0 {
        order.sort_by(|a, b| {
            a.age
                .total_cmp(&b.age)
                .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
        });
    }
    let mut used = HashSet::<String>::new();
    let mut out = Vec::new();
    for anchor in &order {
        if used.contains(&anchor.id.to_string()) {
            continue;
        }
        if let Some((made, chosen)) = candidate(queue, &mut pl, anchor, &order, &used, now) {
            for t in chosen {
                used.insert(t.id.to_string());
            }
            out.push(made);
        }
    }
    for t in order {
        if !used.contains(&t.id.to_string()) {
            continue;
        }
        if own & 4 != 0 {
            queue.call("remove", vslice![t.id]);
            continue;
        }
        tickets.remove(&t.id);
        for key in t.players() {
            if players.get(&key).is_some_and(|v| v.stringify() == t.id) {
                players.remove(&key);
            }
        }
    }
    let formed_now = (whole(queue, "_formed") + out.len() as i64).to_variant();
    queue.set(
        "_formed",
        &formed_now,
    );
    out
}
/// Ends every offered match whose accept deadline has passed; those who did not answer are the guilty ones.
fn expire(host: &mut Obj, now: f64) {
    let mut pending = host.get("_pending").to::<VarDictionary>();
    for id in pending.keys_array().iter_shared() {
        let Some(row) = pending.get(&id).map(|v| v.to::<VarDictionary>()) else {
            continue;
        };
        if float(&row.at("deadline")) > now {
            continue;
        }
        pending.remove(&id);
        let mut made = row.at("m").to::<Obj>();
        let accepted = row.at("accepted").to::<VarDictionary>();
        let mut guilty = VarDictionary::new();
        for pid in made
            .call("player_ids", &[])
            .to::<PackedStringArray>()
            .as_slice()
        {
            if !accepted.contains_key(pid) {
                guilty.set(pid, true);
            }
        }
        host.call(
            "_fall_through",
            vslice![made, guilty, "not everybody accepted"],
        );
    }
}

/// Warns, at most every ten seconds, when a queue's searches ran out of the playlist's budget.
fn budget(host: &mut Obj, queue: &Obj, playlist: &Obj) {
    let id = playlist.get("id").stringify();
    let mut seen = host.get("_budget_seen").to::<VarDictionary>();
    let before = seen.get(&id).map_or(0, |v| v.to::<i64>());
    let count = whole(queue, "budget_exhausted");
    if before == count {
        return;
    }
    let now = Time::singleton().get_ticks_msec() as i64;
    let last = whole(host, "_budget_warn_ms");
    if last >= 0 && now - last < 10000 {
        return;
    }
    host.set("_budget_warn_ms", &now.to_variant());
    seen.set(&id, count);
    godot_warn!(
        "[matchmaking] search budget ran out; anchors left waiting (raise playlist search_budget, 0 = unlimited): {id}, {} since the last warning, search_budget {}",
        count - before,
        whole(playlist, "search_budget")
    );
}

/// The body of `GSMmBalance.split`: ticket indexes per side, empty when the tickets cannot be packed.
pub(super) fn balance(
    sizes: &VarArray,
    strengths: &VarArray,
    sides: i64,
    per_side: i64,
    limit: i64,
) -> VarArray {
    let sizes: Vec<_> = sizes
        .iter_shared()
        .map(|v| float(&v).max(0.0) as usize)
        .collect();
    let strengths: Vec<_> = strengths.iter_shared().map(|v| float(&v)).collect();
    let mut out = VarArray::new();
    if strengths.len() != sizes.len() || sides < 1 || per_side < 0 {
        return out;
    }
    let made = split(&sizes, &strengths, sides as usize, per_side as usize, limit);
    for side in made.unwrap_or_default() {
        let row: VarArray = side.iter().map(|&i| (i as i64).to_variant()).collect();
        out.push(&row.to_variant());
    }
    out
}

pub(super) fn pass(host: &mut Obj) {
    if MAKER.own(host) & 1 != 0 {
        host.call("run_pass", &[]);
        return;
    }
    stock_pass(host);
}

pub(super) fn stock_pass(host: &mut Obj) -> VarArray {
    let now = if MAKER.own(host) & 2 != 0 {
        host.call("_now", &[]).to::<f64>()
    } else {
        float(&host.get("clock_fn").to::<Callable>().call(&[]))
    };
    expire(host, now);
    let mut found = VarArray::new();
    for q in host
        .get("_queues")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        let Ok(mut queue) = q.try_to::<Obj>() else {
            continue;
        };
        let Some(playlist) = obj(&queue, "playlist") else {
            continue;
        };
        let matches = formed(&mut queue, now);
        budget(host, &queue, &playlist);
        for made in matches {
            found.push(&made.to_variant());
            if let Some(mut log) = crate::zz_tick::global("GSLog") {
                let told = made.clone().call("describe", &[]);
                log.call("info", vslice!["matchmaking", "match found", told]);
            }
            let timeout = num(&playlist, "accept_timeout_sec");
            if timeout <= 0.0 {
                if MAKER.own(host) & 4 != 0
                    || obj(host, "allocator").is_some_and(|a| a.has_method("allocate"))
                {
                    host.call("_finish", vslice![made]);
                } else {
                    host.emit_signal("match_ready", vslice![made]);
                }
            } else {
                let deadline = now + timeout;
                host.get("_pending").to::<VarDictionary>().set(
                    &made.get("id"),
                    &vdict! {"m":&made.clone(),"deadline":deadline,"accepted":&VarDictionary::new()},
                );
                host.emit_signal("match_found", vslice![made, deadline]);
            }
        }
    }
    found
}
