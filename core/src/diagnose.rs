//! Works out what most likely caused one stutter, from what the PC was doing around it.

use serde::{Deserialize, Serialize};

/// What the whole PC was doing over the last second.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Sample {
    /// Milliseconds, same clock as the frames.
    pub t: f64,
    /// None when the sim can't be asked.
    pub flying: Option<bool>,
    pub focused: bool,
    /// Cores in use by the sim, and the share of a core its busiest thread used (0 to 1).
    pub sim_cores: f32,
    pub sim_thread: f32,
    pub sim_faults: f32,
    pub sim_read_mb: f32,
    /// Processor speed as a percentage of its base speed.
    pub clock: f32,
    pub dpc: f32,
    pub disk_ms: f32,
    pub ram_free_mb: f32,
    pub commit: f32,
    pub vram_mb: f32,
    pub vram_total_mb: f32,
    /// The busiest other programs, as cores used.
    pub others: Vec<(String, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    GraphicsMemory,
    Memory,
    Disk,
    OtherProgram,
    Driver,
    SlowedDown,
    GraphicsCard,
    SimProcessor,
    Waiting,
    WindowSwitch,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub cause: Cause,
    /// 0 to 1. Above 0.7 is worded as likely, below that as possible.
    pub weight: f32,
    pub evidence: String,
    /// The program's name, for OtherProgram.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

fn reason(cause: Cause, weight: f32, evidence: String) -> Reason {
    Reason { cause, weight, evidence, who: None }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

/// The stuttering frame itself.
#[derive(Clone, Copy, Debug)]
pub struct Hitch {
    pub t: f64,
    pub ms: f32,
    pub cpu: f32,
    pub wait: f32,
    pub gpu: f32,
}

/// Best explanation first; never empty.
pub fn diagnose(hitch: &Hitch, samples: &[Sample]) -> Vec<Reason> {
    let end = hitch.t + hitch.ms as f64 + 1100.0;
    let during: Vec<&Sample> = samples.iter().filter(|s| s.t > hitch.t && s.t <= end).collect();
    let before: Vec<&Sample> = samples.iter().filter(|s| s.t > hitch.t - 60_000.0 && s.t < hitch.t - 1000.0).collect();
    let most = |f: fn(&Sample) -> f32| during.iter().map(|s| f(s)).fold(0.0f32, f32::max);
    let usual = |f: fn(&Sample) -> f32| median(before.iter().map(|s| f(s)).collect());
    let mut out = Vec::new();

    let around: Vec<bool> = samples.iter().filter(|s| (s.t - hitch.t).abs() < 2500.0).map(|s| s.focused).collect();
    if around.windows(2).any(|w| w[0] != w[1]) {
        out.push(reason(Cause::WindowSwitch, 0.95, "You switched between the sim and another window.".into()));
    }

    let (vram, total) = (most(|s| s.vram_mb), most(|s| s.vram_total_mb));
    if total > 0.0 && vram / total >= 0.93 {
        let weight = if vram / total >= 0.97 { 0.9 } else { 0.6 };
        out.push(reason(Cause::GraphicsMemory, weight, format!("Graphics memory was {:.0}% full ({:.1} of {:.1} GB).", (vram / total * 100.0).min(100.0), vram / 1024.0, total / 1024.0)));
    }

    let free = during.iter().map(|s| s.ram_free_mb).fold(f32::MAX, f32::min);
    let faults = most(|s| s.sim_faults);
    let paging = faults > 500.0 && faults > 3.0 * usual(|s| s.sim_faults);
    if !during.is_empty() && (free < 1000.0 || most(|s| s.commit) >= 95.0) {
        out.push(reason(Cause::Memory, if paging { 0.85 } else { 0.5 }, format!("Only {:.1} GB of memory was free.", free / 1024.0)));
    } else {
        let (slow, read) = (most(|s| s.disk_ms), most(|s| s.sim_read_mb));
        if paging && slow >= 15.0 {
            out.push(reason(Cause::Disk, 0.75, format!("The sim was waiting on the drive, which took {slow:.0} ms to answer.")));
        } else if read >= 100.0 && read > 3.0 * usual(|s| s.sim_read_mb) {
            out.push(reason(Cause::Disk, 0.55, format!("The sim loaded {read:.0} MB from the drive in that second.")));
        }
    }

    // Another program that was busier than it had been over the last minute.
    let busiest = during
        .iter()
        .flat_map(|s| &s.others)
        .map(|(name, cores)| {
            let normal = median(before.iter().map(|s| s.others.iter().find(|o| &o.0 == name).map_or(0.0, |o| o.1)).collect());
            (name, *cores, cores - normal)
        })
        .max_by(|a, b| a.2.total_cmp(&b.2));
    if let Some((name, cores, extra)) = busiest.filter(|b| b.2 >= 0.4) {
        let evidence = format!("{name} suddenly got busy, using {cores:.1} processor cores.");
        out.push(Reason { cause: Cause::OtherProgram, weight: if extra >= 1.0 { 0.8 } else { 0.5 }, evidence, who: Some(name.clone()) });
    }

    let dpc = most(|s| s.dpc);
    if dpc >= 4.0 && dpc > 3.0 * usual(|s| s.dpc) {
        out.push(reason(Cause::Driver, if dpc >= 8.0 { 0.75 } else { 0.45 }, format!("Device drivers took {dpc:.0}% of the processor's time.")));
    }

    let normal_clock = usual(|s| s.clock);
    let clock = during.iter().map(|s| s.clock).filter(|c| *c > 0.0).fold(f32::MAX, f32::min);
    let worked = most(|s| s.sim_cores) >= 0.7 * usual(|s| s.sim_cores);
    if normal_clock > 0.0 && clock < 0.75 * normal_clock && worked {
        out.push(reason(Cause::SlowedDown, 0.7, format!("The processor dropped to {:.0}% of its usual speed.", clock / normal_clock * 100.0)));
    }

    if hitch.gpu >= 0.8 * hitch.ms {
        out.push(reason(Cause::GraphicsCard, 0.6, format!("The graphics card spent {:.0} ms on one frame.", hitch.gpu)));
    } else if hitch.cpu >= 0.7 * hitch.ms {
        out.push(reason(Cause::SimProcessor, 0.4, format!("The sim worked for {:.0} ms on one frame before the graphics card could start.", hitch.cpu)));
    } else if hitch.wait >= 0.6 * hitch.ms {
        out.push(reason(Cause::Waiting, 0.35, format!("The sim spent {:.0} ms waiting to show a frame.", hitch.wait)));
    }

    if out.is_empty() {
        out.push(reason(Cause::Unknown, 0.1, "Nothing on the PC stood out.".into()));
    }
    out.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calm(t: f64) -> Sample {
        Sample {
            t, flying: Some(true), focused: true, sim_cores: 4.0, sim_thread: 0.9, sim_faults: 5.0, sim_read_mb: 2.0, clock: 120.0, dpc: 0.5,
            disk_ms: 0.4, ram_free_mb: 12_000.0, commit: 50.0, vram_mb: 9_000.0, vram_total_mb: 16_000.0, others: vec![("Discord".into(), 0.1)],
        }
    }

    /// A minute of calm, then `change` applied to the second holding the stutter.
    fn case(hitch: Hitch, change: impl Fn(&mut Sample)) -> Reason {
        let mut s: Vec<Sample> = (0..64).map(|i| calm(i as f64 * 1000.0)).collect();
        change(&mut s[61]);
        diagnose(&hitch, &s).remove(0)
    }

    const CPU: Hitch = Hitch { t: 60_500.0, ms: 200.0, cpu: 190.0, wait: 10.0, gpu: 20.0 };

    #[test]
    fn names_each_cause() {
        assert_eq!(case(CPU, |_| ()).cause, Cause::SimProcessor);
        assert_eq!(case(Hitch { cpu: 10.0, wait: 190.0, gpu: 185.0, ..CPU }, |_| ()).cause, Cause::GraphicsCard);
        assert_eq!(case(Hitch { cpu: 10.0, wait: 190.0, ..CPU }, |_| ()).cause, Cause::Waiting);
        assert_eq!(case(Hitch { cpu: 90.0, wait: 90.0, ..CPU }, |_| ()).cause, Cause::Unknown);
        assert_eq!(case(CPU, |s| s.vram_mb = 15_800.0).cause, Cause::GraphicsMemory);
        assert_eq!(case(CPU, |s| { s.ram_free_mb = 400.0; s.sim_faults = 3000.0 }).cause, Cause::Memory);
        assert_eq!(case(CPU, |s| { s.disk_ms = 40.0; s.sim_faults = 3000.0 }).cause, Cause::Disk);
        assert_eq!(case(CPU, |s| s.dpc = 12.0).cause, Cause::Driver);
        assert_eq!(case(CPU, |s| s.clock = 60.0).cause, Cause::SlowedDown);
        assert_eq!(case(CPU, |s| s.focused = false).cause, Cause::WindowSwitch);
        let r = case(CPU, |s| s.others.push(("OneDrive".into(), 1.6)));
        assert_eq!((r.cause, r.who.as_deref()), (Cause::OtherProgram, Some("OneDrive")));
    }

    #[test]
    fn a_program_that_is_always_busy_is_not_blamed() {
        let mut s: Vec<Sample> = (0..64).map(|i| calm(i as f64 * 1000.0)).collect();
        s.iter_mut().for_each(|s| s.others = vec![("OBS".into(), 2.0)]);
        assert_eq!(diagnose(&CPU, &s)[0].cause, Cause::SimProcessor);
    }

    #[test]
    fn copes_with_no_samples() {
        assert_eq!(diagnose(&CPU, &[])[0].cause, Cause::SimProcessor);
    }
}
