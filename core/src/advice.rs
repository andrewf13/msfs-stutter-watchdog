//! Turns a flight's numbers into words.

use crate::diagnose::Cause;
use crate::watch::Flight;
use serde::Serialize;
use std::collections::BTreeMap;

pub fn name(cause: Cause) -> &'static str {
    match cause {
        Cause::GraphicsMemory => "Graphics memory full",
        Cause::Memory => "PC memory full",
        Cause::Disk => "Loading from the drive",
        Cause::OtherProgram => "Another program",
        Cause::Driver => "Device drivers",
        Cause::SlowedDown => "Processor slowed down",
        Cause::GraphicsCard => "Graphics card",
        Cause::SimProcessor => "The sim on the processor",
        Cause::Waiting => "Waiting for the screen",
        Cause::WindowSwitch => "You switched windows",
        Cause::Unknown => "Not clear",
    }
}

/// One thing to try, chosen to be easy to undo.
fn next_step(cause: Cause) -> &'static str {
    match cause {
        Cause::GraphicsMemory => "Lower Texture resolution one step in the sim's graphics settings. It uses more graphics memory than anything else.",
        Cause::Memory => "Close your browser and other big programs before flying, then compare the next flight.",
        Cause::Disk => "Check the drive holding the sim's packages isn't nearly full, or busy with a backup or download while you fly.",
        Cause::OtherProgram => "Close it before your next flight, then compare.",
        Cause::Driver => "Unplug USB gear you don't need and pause any network-heavy apps for one flight. Audio, USB and network drivers are the usual culprits.",
        Cause::SlowedDown => "Check the processor's temperature while flying, and that Windows is on the Balanced or High performance power plan.",
        Cause::GraphicsCard => "Lower Volumetric clouds one step. If the whole flight was held back by the graphics card, lower Render scaling as well.",
        Cause::SimProcessor => "Lower Terrain level of detail by 50, or turn down air and airport traffic. If you have a lot of add-ons, fly once with an empty Community folder.",
        Cause::Waiting => "Set a frame rate limit you can always hold, such as 30, in one place only: the sim or your graphics driver, not both.",
        Cause::WindowSwitch | Cause::Unknown => "Fly again and see if a pattern turns up.",
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Share {
    pub cause: Cause,
    pub name: &'static str,
    pub stutters: usize,
    /// Share of all the time lost to stutters.
    pub share: f32,
    /// Program names, for OtherProgram.
    pub who: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    pub headline: String,
    pub detail: String,
    pub next: Option<String>,
    pub causes: Vec<Share>,
    pub limit: String,
}

pub fn verdict(f: &Flight) -> Verdict {
    let mut sums: BTreeMap<Cause, (usize, f32, BTreeMap<String, usize>)> = BTreeMap::new();
    for s in f.counted() {
        let top = s.reasons.first();
        let entry = sums.entry(top.map_or(Cause::Unknown, |r| r.cause)).or_default();
        entry.0 += 1;
        entry.1 += s.ms;
        if let Some(who) = top.and_then(|r| r.who.clone()) {
            *entry.2.entry(who).or_default() += 1;
        }
    }
    let total: f32 = sums.values().map(|v| v.1).sum();
    let mut causes: Vec<Share> = sums
        .into_iter()
        .map(|(cause, (stutters, ms, who))| {
            let mut who: Vec<(String, usize)> = who.into_iter().collect();
            who.sort_by(|a, b| b.1.cmp(&a.1));
            Share { cause, name: name(cause), stutters, share: ms / total, who: who.into_iter().take(3).map(|w| w.0).collect() }
        })
        .collect();
    causes.sort_by(|a, b| b.share.total_cmp(&a.share));

    let count = f.counted().count();
    let worst = f.counted().map(|s| s.ms).fold(0.0, f32::max);
    let limit = limit(f);
    if f.minutes < 1.0 {
        return Verdict { headline: "Too short to say".into(), detail: "This one ended before things settled down.".into(), next: None, causes, limit };
    }
    let times = if count == 1 { "1 stutter".to_string() } else { format!("{count} stutters") };
    let long = if worst >= 1000.0 { format!("{:.1} seconds", worst / 1000.0) } else { format!("{worst:.0} ms") };
    let detail = if count == 0 { format!("No stutters in {:.0} minutes.", f.minutes) } else { format!("{times} in {:.0} minutes. The longest was {long}.", f.minutes) };
    let Some(top) = causes.first().filter(|_| f.rate() >= 1.0) else {
        return Verdict { headline: "Smooth flight".into(), detail, next: None, causes, limit };
    };
    let what = match top.who.first() {
        Some(who) if top.cause == Cause::OtherProgram => who.clone(),
        _ => plain(top.cause).to_string(),
    };
    let headline = match (top.cause, top.share >= 0.6) {
        (Cause::Unknown, _) => "No clear cause yet".to_string(),
        (_, true) => format!("Mostly {what}"),
        (_, false) => format!("A mix, led by {what}"),
    };
    let next = Some(match top.who.first() {
        Some(who) if top.cause == Cause::OtherProgram => format!("Close {who} before your next flight, then compare."),
        _ => next_step(top.cause).to_string(),
    });
    Verdict { headline, detail, next, causes, limit }
}

/// The cause inside a sentence.
fn plain(cause: Cause) -> &'static str {
    match cause {
        Cause::GraphicsMemory => "graphics memory filling up",
        Cause::Memory => "the PC running out of memory",
        Cause::Disk => "loading from the drive",
        Cause::OtherProgram => "another program",
        Cause::Driver => "device drivers",
        Cause::SlowedDown => "the processor slowing itself down",
        Cause::GraphicsCard => "the graphics card",
        Cause::SimProcessor => "the sim overloading the processor",
        Cause::Waiting => "frames waiting for the screen",
        Cause::WindowSwitch => "switching windows",
        Cause::Unknown => "something unclear",
    }
}

/// The question everyone asks: is it the CPU or the GPU?
fn limit(f: &Flight) -> String {
    let l = f.limits;
    let (what, share) = [("your processor", l.processor), ("your graphics card", l.graphics), ("a frame rate limit", l.capped)].into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    if share > 0.0 && !f.knew_graphics {
        return "The graphics card's side couldn't be measured on this PC, so it can't say whether the processor or graphics card set your frame rate.".into();
    }
    if share == 0.0 { "Not enough flying to say.".into() } else { format!("Your frame rate was set by {what} for {:.0}% of the flight.", share * 100.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnose::Reason;
    use crate::watch::{Limits, Stutter};

    fn stutter(cause: Cause, ms: f32, who: Option<&str>) -> Stutter {
        Stutter { at: 1.0, ms, frames: 1, reasons: vec![Reason { cause, weight: 0.8, evidence: String::new(), who: who.map(Into::into) }] }
    }

    fn flight(stutters: Vec<Stutter>) -> Flight {
        Flight { minutes: 30.0, knew_graphics: true, stutters, limits: Limits { processor: 0.8, graphics: 0.2, capped: 0.0 }, ..Default::default() }
    }

    #[test]
    fn says_what_it_was() {
        let v = verdict(&flight(vec![stutter(Cause::OtherProgram, 200.0, Some("OneDrive")); 9]));
        assert_eq!(v.headline, "Mostly OneDrive");
        assert_eq!(v.next.unwrap(), "Close OneDrive before your next flight, then compare.");
        assert_eq!(v.detail, "9 stutters in 30 minutes. The longest was 200 ms.");
        assert!(v.limit.contains("your processor for 80%"));
    }

    #[test]
    fn a_mix_is_called_a_mix() {
        let v = verdict(&flight([vec![stutter(Cause::GraphicsMemory, 100.0, None); 5], vec![stutter(Cause::Disk, 100.0, None); 4]].concat()));
        assert_eq!(v.headline, "A mix, led by graphics memory filling up");
        assert_eq!(v.causes.len(), 2);
    }

    #[test]
    fn quiet_flights_are_smooth() {
        assert_eq!(verdict(&flight(vec![])).headline, "Smooth flight");
        // Switching windows isn't the PC's fault.
        assert_eq!(verdict(&flight(vec![stutter(Cause::WindowSwitch, 900.0, None); 20])).headline, "Smooth flight");
        assert_eq!(verdict(&Flight::default()).headline, "Too short to say");
    }
}
