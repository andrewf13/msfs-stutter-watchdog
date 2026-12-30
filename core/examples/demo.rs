//! Makes up a few weeks of flying and runs it through the real code, for the README's pictures and
//! for working on the screens without Windows. Prints JSON.

use serde_json::json;
use watchdog_core::advice::verdict;
use watchdog_core::changes::{with_names, Change, Entry};
use watchdog_core::compare::{batches, best};
use watchdog_core::diagnose::Sample;
use watchdog_core::frames::Frame;
use watchdog_core::watch::{Flight, Watcher};

const DAY: i64 = 86_400_000;
const START: i64 = 1_796_100_000_000; // early December 2026

/// Repeatable "random" numbers from 0 to 1.
struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 100_000) as f64 / 100_000.0
    }
}

/// `trouble` lists (stutters every ten minutes, what causes them).
fn fly(id: i64, aircraft: &str, minutes: f64, base: f64, trouble: &[(f64, &str)]) -> Flight {
    let mut dice = Dice(id as u64);
    let mut w = Watcher::new(id);
    w.aircraft(aircraft);
    let (mut t, mut next, mut extra) = (0.0f64, 0.0f64, None);
    while t < minutes * 60_000.0 {
        let hour = t / 60_000.0;
        let usual = base + 5.0 * (hour / 7.0).sin() + dice.roll() * 3.0;
        let mut ms = usual;
        for (often, cause) in trouble {
            if dice.roll() < often / 600.0 * usual / 1000.0 {
                ms = 70.0 + 500.0 * dice.roll().powi(4) + 60.0 * dice.roll();
                extra = Some(*cause);
            }
        }
        let gpu = if ms == usual { ms * 0.7 } else { 18.0 };
        w.frame(Frame { t, ms: ms as f32, cpu: (ms * 0.93) as f32, wait: (ms * 0.07) as f32, gpu: gpu as f32 });
        t += ms;
        while next <= t {
            let mut s = Sample {
                t: next, flying: Some(true), focused: true, sim_cores: 5.0, sim_thread: 0.93, sim_faults: 4.0, sim_read_mb: 3.0, clock: 128.0, dpc: 0.4, disk_ms: 0.3,
                ram_free_mb: 13_000.0, commit: 52.0, vram_mb: (10_200.0 + 900.0 * (hour / 9.0).sin()) as f32, vram_total_mb: 16_384.0, others: vec![("Discord".into(), 0.2)],
            };
            match extra.take() {
                Some("vram") => s.vram_mb = 16_100.0,
                Some("sim") | None => {}
                Some(who) => s.others.push((who.into(), 1.4)),
            }
            w.sample(s);
            next += 1000.0;
        }
    }
    w.finish(id + (minutes * 60_000.0) as i64)
}

fn change(group: &str, key: &str, from: Option<&str>, to: Option<&str>) -> Change {
    Change { group: group.into(), key: key.into(), from: from.map(Into::into), to: to.map(Into::into) }
}

fn main() {
    let (cessna, tbm) = ("Cessna 152", "TBM 930");
    let at = |day: i64, hour: i64| START + day * DAY + hour * 3_600_000;
    let calm: &[(f64, &str)] = &[(1.4, "sim")];
    let flights = vec![
        fly(at(0, 1), tbm, 48.0, 22.0, calm),
        fly(at(2, 2), tbm, 61.0, 22.0, calm),
        fly(at(5, 1), tbm, 44.0, 27.0, &[(7.0, "sim"), (3.0, "vram")]),
        fly(at(6, 3), tbm, 38.0, 27.0, &[(6.0, "sim"), (4.0, "vram")]),
        fly(at(9, 1), tbm, 52.0, 22.0, calm),
        fly(at(13, 2), cessna, 35.0, 20.0, &[(1.0, "sim")]),
        fly(at(14, 1), tbm, 41.0, 22.0, calm),
        fly(at(17, 1), tbm, 57.0, 22.0, &[(1.2, "sim"), (6.5, "OneDrive")]),
    ];
    let entries = vec![
        Entry { at: at(4, 0), changes: vec![change("msfs", "Graphics/Terrain/LoDFactor", Some("2"), Some("4")), change("msfs", "Graphics/Texture/Quality", Some("HIGH"), Some("ULTRA"))], note: None },
        Entry { at: at(8, 0), changes: vec![change("msfs", "Graphics/Terrain/LoDFactor", Some("4"), Some("2")), change("msfs", "Graphics/Texture/Quality", Some("ULTRA"), Some("HIGH"))], note: None },
        Entry { at: at(12, 0), changes: vec![change("addons", "example-airport-scenery", None, Some("1.2.0")), change("windows", "Windows version", Some("26H2 (26300.7000)"), Some("26H2 (26300.7120)"))], note: None },
        Entry { at: at(13, 9), changes: vec![change("programs", "Discord", Some("1.0.9180"), Some("1.0.9181")), change("programs", "Mozilla Firefox", Some("146.0"), Some("146.0.1"))], note: None },
        Entry { at: at(16, 0), changes: vec![change("startup", "OneDrive", Some("Off"), Some("On"))], note: None },
        Entry { at: at(16, 1), changes: vec![], note: Some("Turned on EXPO in the BIOS".into()) },
    ];
    println!("{}", json!({
        "overview": {
            "status": { "state": "waiting", "stutters": 0, "since": null, "problem": null }, "allowed": true, "autostart": true, "version": "0.1.0",
            "flights": flights.iter().rev().map(|f| json!({ "id": f.id, "aircraft": f.aircraft, "minutes": f.minutes, "stutters": f.counted().count(), "rate": f.rate(), "headline": verdict(f).headline })).collect::<Vec<_>>(),
            "batches": with_names(batches(&flights, &entries)), "best": with_names(best(&flights, &entries)), "ignored": 0,
        },
        "details": flights.iter().map(|f| (f.id.to_string(), json!({ "flight": f, "verdict": verdict(f), "rate": f.rate() }))).collect::<serde_json::Map<_, _>>(),
    }));
}
