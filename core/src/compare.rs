//! Did a change help? Compares the flights either side of it.

use crate::changes::{net, Change, Entry};
use crate::watch::Flight;
use serde::Serialize;

/// Shorter flights say too little.
pub const ENOUGH_MINUTES: f32 = 5.0;
const MOST_FLIGHTS: usize = 5;
/// Minutes needed on each side before calling it.
const SIDE_MINUTES: f32 = 20.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Side {
    pub flights: usize,
    pub minutes: f32,
    pub stutters: usize,
    /// Every ten minutes.
    pub rate: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    Better,
    Worse,
    Same,
    /// Not enough flying on one side yet.
    TooSoon,
    /// Only programs updating themselves, so not compared.
    Routine,
}

/// Something the pilot wrote. `at` is how it's found again to delete.
#[derive(Clone, Debug, Serialize)]
pub struct Note {
    pub at: i64,
    pub text: String,
}

/// Everything changed between one flight and the next.
#[derive(Clone, Debug, Serialize)]
pub struct Batch {
    pub at: i64,
    pub changes: Vec<Change>,
    pub notes: Vec<Note>,
    pub before: Side,
    pub after: Side,
    pub effect: Effect,
    /// Set when only flights in this aircraft were compared.
    pub aircraft: Option<String>,
    /// The flights either side weren't in the same aircraft, which can matter more than a setting.
    pub other_aircraft: bool,
}

fn side(flights: &[&Flight]) -> Side {
    let minutes: f32 = flights.iter().map(|f| f.minutes).sum();
    let stutters = flights.iter().map(|f| f.counted().count()).sum();
    Side { flights: flights.len(), minutes, stutters, rate: if minutes > 0.0 { stutters as f32 / minutes * 10.0 } else { 0.0 } }
}

/// Stutters come at random, so a small difference means nothing. This asks for one that's both
/// big enough to feel and unlikely to be luck.
pub fn effect(before: Side, after: Side) -> Effect {
    if before.minutes < SIDE_MINUTES || after.minutes < SIDE_MINUTES {
        return Effect::TooSoon;
    }
    let (b, a) = (before.stutters as f32, after.stutters as f32);
    let expected = (b + a) * after.minutes / (before.minutes + after.minutes);
    let spread = (expected * before.minutes / (before.minutes + after.minutes)).sqrt();
    let sure = spread > 0.0 && ((a - expected) / spread).abs() >= 2.0;
    let (low, high) = (before.rate.min(after.rate), before.rate.max(after.rate));
    if !sure || high - low < 1.0 || high < 1.4 * low {
        Effect::Same
    } else if after.rate > before.rate {
        Effect::Worse
    } else {
        Effect::Better
    }
}

fn aircraft<'a>(flights: &[&'a Flight]) -> Vec<&'a str> {
    let mut names: Vec<&str> = flights.iter().map(|f| f.aircraft.as_str()).filter(|a| !a.is_empty()).collect();
    names.sort();
    names.dedup();
    names
}

/// The aircraft flown long enough on both sides to compare like with like.
fn shared<'a>(earlier: &[&'a Flight], later: &[&'a Flight]) -> Option<&'a str> {
    let flown = |flights: &[&Flight], name: &str| flights.iter().filter(|f| f.aircraft == name).map(|f| f.minutes).sum::<f32>();
    aircraft(earlier)
        .into_iter()
        .map(|name| (name, flown(earlier, name).min(flown(later, name))))
        .filter(|(_, minutes)| *minutes >= SIDE_MINUTES)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(name, _)| name)
}

/// Newest first. `flights` and `entries` are oldest first.
pub fn batches(flights: &[Flight], entries: &[Entry]) -> Vec<Batch> {
    let flights: Vec<&Flight> = flights.iter().filter(|f| f.minutes >= ENOUGH_MINUTES).collect();
    // Group entries by the flight that follows them.
    let mut groups: Vec<(usize, Vec<&Entry>)> = Vec::new();
    for e in entries {
        let next = flights.partition_point(|f| f.id < e.at);
        match groups.last_mut() {
            Some((n, list)) if *n == next => list.push(e),
            _ => groups.push((next, vec![e])),
        }
    }
    groups.retain(|(_, list)| list.iter().any(|e| e.note.is_some()) || !net(list.iter().copied()).is_empty());

    // Only real changes mark where one comparison stops and the next begins.
    let real = |list: &[&Entry]| list.iter().any(|e| e.note.is_some()) || net(list.iter().copied()).iter().any(|c| !c.routine());
    let edges: Vec<usize> = groups.iter().filter(|(_, list)| real(list)).map(|(next, _)| *next).collect();

    let mut out = Vec::new();
    for (next, list) in &groups {
        let from = edges.iter().copied().filter(|e| e < next).max().unwrap_or(0);
        let to = edges.iter().copied().filter(|e| e > next).min().unwrap_or(flights.len());
        let (mut earlier, mut later) = (flights[from..*next].to_vec(), flights[*next..to].to_vec());
        let same = shared(&earlier, &later).map(str::to_string);
        let other_aircraft = same.is_none() && {
            let (x, y) = (aircraft(&earlier), aircraft(&later));
            !x.is_empty() && !y.is_empty() && x != y
        };
        let mixed = aircraft(&earlier).len() > 1 || aircraft(&later).len() > 1;
        if let Some(name) = &same {
            earlier.retain(|f| &f.aircraft == name);
            later.retain(|f| &f.aircraft == name);
        }
        let earlier = &earlier[earlier.len().saturating_sub(MOST_FLIGHTS)..];
        later.truncate(MOST_FLIGHTS);
        let (before, after) = (side(earlier), side(&later));
        out.push(Batch {
            at: list.last().unwrap().at,
            changes: net(list.iter().copied()),
            notes: list.iter().filter_map(|e| Some(Note { at: e.at, text: e.note.clone()? })).collect(),
            before,
            after,
            effect: if real(list) { effect(before, after) } else { Effect::Routine },
            aircraft: same.filter(|_| mixed),
            other_aircraft,
        });
    }
    out.reverse();
    out
}

/// The smoothest flight worth trusting, and what has changed since.
#[derive(Clone, Debug, Serialize)]
pub struct Best {
    pub id: i64,
    pub rate: f32,
    pub changes: Vec<Change>,
}

pub fn best(flights: &[Flight], entries: &[Entry]) -> Option<Best> {
    let f = flights.iter().filter(|f| f.minutes >= SIDE_MINUTES).min_by(|a, b| a.rate().total_cmp(&b.rate()).then(b.id.cmp(&a.id)))?;
    Some(Best { id: f.id, rate: f.rate(), changes: net(entries.iter().filter(|e| e.at > f.id)) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Stutter;

    fn flight(id: i64, minutes: f32, stutters: usize) -> Flight {
        let s = Stutter { at: 0.0, ms: 100.0, frames: 1, reasons: vec![] };
        Flight { id, minutes, aircraft: "C152".into(), stutters: vec![s; stutters], ..Default::default() }
    }

    fn changed(at: i64, key: &str, from: &str, to: &str) -> Entry {
        Entry { at, changes: vec![Change { group: "msfs".into(), key: key.into(), from: Some(from.into()), to: Some(to.into()) }], note: None }
    }

    #[test]
    fn spots_a_change_that_made_it_worse_then_better() {
        let flights = [flight(10, 40.0, 4), flight(20, 40.0, 5), flight(40, 40.0, 30), flight(50, 40.0, 26), flight(70, 45.0, 4)];
        let entries = [changed(30, "TLOD", "2", "4"), changed(60, "TLOD", "4", "2")];
        let b = batches(&flights, &entries);
        assert_eq!(b.iter().map(|b| b.effect).collect::<Vec<_>>(), [Effect::Better, Effect::Worse]);
        assert_eq!((b[1].before.flights, b[1].after.flights), (2, 2));
        // The smoothest flight is the last, so nothing has changed since.
        let best = best(&flights, &entries).unwrap();
        assert_eq!((best.id, best.changes.len()), (70, 0));
    }

    #[test]
    fn does_not_cry_wolf() {
        assert_eq!(effect(side(&[&flight(1, 30.0, 3)]), side(&[&flight(2, 30.0, 6)])), Effect::Same);
        assert_eq!(effect(side(&[&flight(1, 30.0, 0)]), side(&[&flight(2, 30.0, 0)])), Effect::Same);
        assert_eq!(effect(side(&[&flight(1, 30.0, 3)]), side(&[&flight(2, 6.0, 9)])), Effect::TooSoon);
        assert_eq!(effect(side(&[]), side(&[&flight(2, 60.0, 9)])), Effect::TooSoon);
    }

    #[test]
    fn changes_between_two_flights_are_one_batch() {
        let flights = [flight(10, 30.0, 1), flight(40, 30.0, 1)];
        let entries = [changed(20, "A", "1", "2"), changed(25, "B", "1", "2"), changed(30, "A", "2", "1")];
        let b = batches(&flights, &entries);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].changes.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["B"]);
    }

    #[test]
    fn programs_updating_themselves_do_not_split_the_flying() {
        let flights = [flight(10, 40.0, 4), flight(30, 40.0, 30), flight(50, 40.0, 30)];
        let mut update = changed(40, "Discord", "1.0", "1.1");
        update.changes[0].group = "programs".into();
        let b = batches(&flights, &[changed(20, "TLOD", "2", "4"), update]);
        assert_eq!((b[0].effect, b[1].effect, b[1].after.flights), (Effect::Routine, Effect::Worse, 2));
    }

    #[test]
    fn compares_the_same_aircraft_when_it_can() {
        let plane = |id, stutters, name: &str| Flight { aircraft: name.into(), ..flight(id, 40.0, stutters) };
        let all = [plane(10, 4, "C152"), plane(15, 40, "TBM"), plane(30, 5, "C152")];
        let b = batches(&all, &[changed(20, "TLOD", "2", "4")]);
        assert_eq!((b[0].effect, b[0].aircraft.as_deref(), b[0].other_aircraft), (Effect::Same, Some("C152"), false));
        // Nothing in common: still compared, but it says so.
        assert!(batches(&all[1..], &[changed(20, "TLOD", "2", "4")])[0].other_aircraft);
    }

    #[test]
    fn notes_count_as_changes() {
        let note = Entry { at: 20, note: Some("Turned PBO on in the BIOS".into()), ..Default::default() };
        assert_eq!(batches(&[flight(10, 30.0, 1)], &[note])[0].notes.len(), 1);
    }
}
