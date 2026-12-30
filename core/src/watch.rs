//! Follows a flight frame by frame. Uses the same small amount of memory however long it is.

use crate::diagnose::{diagnose, Cause, Hitch, Reason, Sample};
use crate::frames::Frame;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Frames wait this long, so what the PC did just after a stutter is known too.
const LAG: f64 = 3000.0;
/// Samples kept for comparing a stutter with the minute before it.
const KEEP: f64 = 70_000.0;
/// The first part of a flight is still loading scenery, so it isn't counted.
const SETTLE: f64 = 30_000.0;
/// A stop this long is a loading screen, not a stutter.
const LOADING: f32 = 5000.0;
const RECENT: usize = 120;
/// Stutters closer together than this feel like one.
const JOIN: f64 = 500.0;
const MOST_STUTTERS: usize = 3000;
const CHART_POINTS: usize = 400;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stutter {
    /// Seconds into the flight.
    pub at: f32,
    /// The worst single frame, and how many frames it took to recover.
    pub ms: f32,
    pub frames: u32,
    pub reasons: Vec<Reason>,
}

/// What set the frame rate, as shares of the flight adding to 1.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Limits {
    pub processor: f32,
    pub graphics: f32,
    pub capped: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Flight {
    /// When it started, in milliseconds since 1970. Also its name on disk.
    pub id: i64,
    pub ended: i64,
    pub aircraft: String,
    /// Minutes counted: flying, after things settled.
    pub minutes: f32,
    pub fps: f32,
    /// The frame rate during the slowest 1% of frames.
    pub low_fps: f32,
    pub limits: Limits,
    pub vram_peak: f32,
    pub ram_low_mb: f32,
    /// False when the sim couldn't be asked, so menus may be counted.
    pub knew_flying: bool,
    /// False when the graphics card's share of each frame couldn't be measured.
    pub knew_graphics: bool,
    pub stutters: Vec<Stutter>,
    /// Seconds in, average ms, worst ms.
    pub chart: Vec<(u32, f32, f32)>,
}

impl Flight {
    /// Switching windows is the pilot's doing, so it doesn't count against the PC.
    pub fn counted(&self) -> impl Iterator<Item = &Stutter> {
        self.stutters.iter().filter(|s| s.reasons.first().is_none_or(|r| r.cause != Cause::WindowSwitch))
    }

    /// Stutters every ten minutes.
    pub fn rate(&self) -> f32 {
        if self.minutes <= 0.0 { 0.0 } else { self.counted().count() as f32 / self.minutes * 10.0 }
    }
}

pub struct Watcher {
    flight: Flight,
    first: Option<f64>,
    settled: Option<f64>,
    waiting: VecDeque<Frame>,
    samples: VecDeque<Sample>,
    recent: VecDeque<f32>,
    /// Frame times counted in 0.25 ms steps, for the slowest 1%.
    steps: Vec<u32>,
    frames: u64,
    total_ms: f64,
    limit_ms: [f64; 3],
    /// The stutter still going: when it was last seen, its worst frame, and frames so far.
    open: Option<(f64, Hitch, u32)>,
    second: (u32, f32, u32, f32),
}

impl Watcher {
    pub fn new(started: i64) -> Self {
        Watcher {
            flight: Flight { id: started, ram_low_mb: f32::MAX, ..Default::default() },
            first: None,
            settled: None,
            waiting: VecDeque::new(),
            samples: VecDeque::new(),
            recent: VecDeque::with_capacity(RECENT + 1),
            steps: vec![0; 4000],
            frames: 0,
            total_ms: 0.0,
            limit_ms: [0.0; 3],
            open: None,
            second: (0, 0.0, 0, 0.0),
        }
    }

    pub fn aircraft(&mut self, name: &str) {
        if !name.is_empty() {
            self.flight.aircraft = name.to_string();
        }
    }

    pub fn frame(&mut self, frame: Frame) {
        self.waiting.push_back(frame);
    }

    pub fn sample(&mut self, sample: Sample) {
        let now = sample.t;
        self.samples.push_back(sample);
        while self.waiting.front().is_some_and(|f| f.t + LAG <= now) {
            let f = self.waiting.pop_front().unwrap();
            self.count(f);
        }
        // Keep a minute before the oldest frame still waiting.
        let oldest = self.waiting.front().map_or(now, |f| f.t) - KEEP;
        while self.samples.front().is_some_and(|s| s.t < oldest) {
            self.samples.pop_front();
        }
    }

    pub fn id(&self) -> i64 {
        self.flight.id
    }

    pub fn stutters(&self) -> usize {
        self.flight.stutters.len()
    }

    fn count(&mut self, f: Frame) {
        let Some(s) = self.samples.iter().rev().find(|s| s.t <= f.t).or(self.samples.front()) else { return };
        if s.flying == Some(false) || f.ms >= LOADING {
            self.close();
            self.settled = None;
            self.recent.clear();
            return;
        }
        let (thread, vram, free) = (s.sim_thread, if s.vram_total_mb > 0.0 { s.vram_mb / s.vram_total_mb } else { 0.0 }, s.ram_free_mb);
        self.flight.knew_flying |= s.flying.is_some();
        let first = *self.first.get_or_insert(f.t);
        if f.t - *self.settled.get_or_insert(f.t) < SETTLE {
            return;
        }

        self.flight.knew_graphics |= f.gpu > 0.0;
        self.frames += 1;
        self.total_ms += f.ms as f64;
        self.steps[((f.ms * 4.0) as usize).min(3999)] += 1;
        self.flight.vram_peak = self.flight.vram_peak.max(vram);
        self.flight.ram_low_mb = self.flight.ram_low_mb.min(free);
        // A frame limiter inside the sim looks like processor work, but no thread is flat out.
        let limit = if f.gpu >= 0.9 * f.ms { 1 } else if f.cpu >= 0.6 * f.ms && thread >= 0.75 { 0 } else { 2 };
        self.limit_ms[limit] += f.ms as f64;

        let at = ((f.t - first) / 1000.0) as u32;
        if at != self.second.0 {
            self.end_second();
            self.second = (at, 0.0, 0, 0.0);
        }
        self.second.1 += f.ms;
        self.second.2 += 1;
        self.second.3 = self.second.3.max(f.ms);

        if self.open.is_some_and(|(last, ..)| f.t - last > JOIN) {
            self.close();
        }
        if self.is_stutter(f.ms) {
            let hitch = Hitch { t: f.t, ms: f.ms, cpu: f.cpu, wait: f.wait, gpu: f.gpu };
            let end = f.t + f.ms as f64;
            self.open = Some(match self.open {
                Some((_, worst, n)) => (end, if f.ms > worst.ms { hitch } else { worst }, n + 1),
                None => (end, hitch, 1),
            });
        }
        // Slow frames count too. A few don't move what's usual, but if the sim settles at a lower
        // frame rate, that becomes the new usual.
        self.recent.push_back(f.ms);
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
    }

    /// The slower frames lately. Not the average: frame generation makes every second frame almost
    /// instant, which would drag an average down.
    fn usual(&self) -> f32 {
        let mut v: Vec<f32> = self.recent.iter().copied().collect();
        let i = v.len() * 3 / 4;
        if v.is_empty() { 0.0 } else { *v.select_nth_unstable_by(i, f32::total_cmp).1 }
    }

    fn is_stutter(&self, ms: f32) -> bool {
        // Cheap test first: this runs on every frame.
        if self.recent.len() < RECENT / 2 || ms < 25.0 {
            return false;
        }
        let usual = self.usual();
        ms > 2.0 * usual && ms - usual > 15.0
    }

    fn close(&mut self) {
        let Some((_, worst, frames)) = self.open.take() else { return };
        // A long run of slow frames that turned out to be the new usual is a lower frame rate.
        let slowdown = frames as usize >= RECENT / 5 && worst.ms <= 2.0 * self.usual();
        if slowdown || self.flight.stutters.len() >= MOST_STUTTERS {
            return;
        }
        let samples: Vec<Sample> = self.samples.iter().filter(|s| (s.t - worst.t).abs() < KEEP).cloned().collect();
        let mut reasons = diagnose(&worst, &samples);
        reasons.truncate(3);
        let at = (worst.t - self.first.unwrap_or(worst.t)) / 1000.0;
        self.flight.stutters.push(Stutter { at: at as f32, ms: worst.ms, frames, reasons });
    }

    fn end_second(&mut self) {
        let (at, sum, n, worst) = self.second;
        if n > 0 {
            self.flight.chart.push((at, sum / n as f32, worst));
        }
    }

    /// The flight so far, for saving as it goes.
    pub fn so_far(&self, ended: i64) -> Flight {
        let mut f = self.flight.clone();
        f.ended = ended;
        f.minutes = (self.total_ms / 60_000.0) as f32;
        if self.frames > 0 {
            f.fps = (self.frames as f64 * 1000.0 / self.total_ms) as f32;
            let slow = (self.frames / 100).max(1);
            let mut seen = 0u64;
            let step = (0..self.steps.len()).rev().find(|&i| { seen += self.steps[i] as u64; seen >= slow }).unwrap_or(0);
            f.low_fps = 1000.0 / ((step as f32 + 0.5) / 4.0);
            let share = |i: usize| (self.limit_ms[i] / self.total_ms) as f32;
            f.limits = Limits { processor: share(0), graphics: share(1), capped: share(2) };
        } else {
            f.ram_low_mb = 0.0;
        }
        f.chart = shrink(&f.chart);
        f
    }

    pub fn finish(mut self, ended: i64) -> Flight {
        while let Some(f) = self.waiting.pop_front() {
            self.count(f);
        }
        self.close();
        self.end_second();
        self.so_far(ended)
    }
}

/// Fewer points, keeping every group's worst frame so no stutter disappears from the chart.
fn shrink(chart: &[(u32, f32, f32)]) -> Vec<(u32, f32, f32)> {
    let size = chart.len().div_ceil(CHART_POINTS).max(1);
    chart
        .chunks(size)
        .map(|c| (c[0].0, c.iter().map(|p| p.1).sum::<f32>() / c.len() as f32, c.iter().map(|p| p.2).fold(0.0, f32::max)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: f64, flying: Option<bool>) -> Sample {
        Sample { t, flying, focused: true, sim_cores: 4.0, sim_thread: 0.95, clock: 100.0, ram_free_mb: 9000.0, commit: 40.0, vram_mb: 8000.0, vram_total_mb: 16000.0, ..Default::default() }
    }

    /// Runs `secs` of flight; `frame` gives each frame's time and `flying` what the sim says.
    fn fly(secs: f64, flying: impl Fn(f64) -> Option<bool>, mut frame: impl FnMut(u32, f64) -> f32) -> Flight {
        let mut w = Watcher::new(1);
        let (mut t, mut next, mut n) = (5000.0, 5000.0, 0);
        while t < 5000.0 + secs * 1000.0 {
            while next <= t {
                w.sample(sample(next, flying(next)));
                next += 1000.0;
            }
            let ms = frame(n, t);
            w.frame(Frame { t, ms, cpu: ms * 0.9, wait: ms * 0.1, gpu: ms * 0.4 });
            t += ms as f64;
            n += 1;
        }
        w.finish(2)
    }

    #[test]
    fn a_smooth_flight_has_no_stutters() {
        let f = fly(300.0, |_| Some(true), |n, _| 20.0 + (n % 5) as f32);
        assert_eq!(f.stutters.len(), 0);
        assert!((f.fps - 45.0).abs() < 1.5, "{}", f.fps);
        assert!((f.minutes - 4.5).abs() < 0.1, "{}", f.minutes);
        assert!(f.limits.processor > 0.99 && f.knew_flying);
        assert!(f.chart.len() <= CHART_POINTS);
    }

    #[test]
    fn counts_each_stutter_once() {
        // One at frame 3000, and a rough patch of three slow frames at 5000.
        let f = fly(300.0, |_| Some(true), |n, _| match n { 3000 => 180.0, 5000 | 5002 | 5004 => 90.0, _ => 20.0 });
        assert_eq!(f.stutters.iter().map(|s| (s.ms, s.frames)).collect::<Vec<_>>(), [(180.0, 1), (90.0, 3)]);
        assert_eq!(f.stutters[0].reasons[0].cause, Cause::SimProcessor);
        assert!((f.stutters[0].at - 60.0).abs() < 1.0);
        assert!(f.chart.iter().any(|p| p.2 == 180.0));
        assert!((f.rate() - 2.0 / f.minutes * 10.0).abs() < 0.001);
    }

    #[test]
    fn frame_generation_is_not_a_stutter() {
        assert_eq!(fly(120.0, |_| Some(true), |n, _| if n % 2 == 0 { 1.0 } else { 40.0 }).stutters.len(), 0);
    }

    #[test]
    fn a_lower_frame_rate_is_not_a_stutter() {
        // Dropping from 50 to 33 fps over a city: slower, but smooth.
        assert_eq!(fly(200.0, |_| Some(true), |n, _| if n < 5000 { 20.0 } else { 30.0 }).stutters.len(), 0);
    }

    #[test]
    fn stutters_still_count_after_the_frame_rate_drops() {
        // 50 fps, then a steady 17 fps with two freezes 40 seconds apart.
        let f = fly(300.0, |_| Some(true), |n, _| match n { 6000 | 6700 => 300.0, 0..5000 => 20.0, _ => 60.0 });
        assert_eq!(f.stutters.iter().map(|s| (s.ms, s.frames)).collect::<Vec<_>>(), [(300.0, 1), (300.0, 1)]);
    }

    #[test]
    fn menus_and_loading_are_left_out() {
        let menu = |t: f64| Some(t > 100_000.0);
        let f = fly(300.0, menu, |n, t| if t < 101_000.0 && n % 200 == 199 { 400.0 } else { 20.0 });
        assert_eq!(f.stutters.len(), 0);
        assert!(f.minutes < 3.1, "{}", f.minutes);
        let f = fly(300.0, |_| None, |n, _| if n == 4000 { 9000.0 } else { 20.0 });
        assert_eq!(f.stutters.len(), 0);
        assert!(!f.knew_flying);
    }

    #[test]
    fn an_empty_flight_is_fine() {
        let f = Watcher::new(1).finish(2);
        assert_eq!((f.minutes, f.fps, f.rate()), (0.0, 0.0, 0.0));
        serde_json::to_string(&f).unwrap();
    }
}
