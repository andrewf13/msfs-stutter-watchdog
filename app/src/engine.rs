//! Waits for the sim, watches each flight, and keeps the history up to date.

use crate::capture::{Capture, Depth};
use crate::meter::Meter;
use crate::simlink::SimLink;
use crate::{processes, settings, win};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use watchdog_core::store::Store;
use watchdog_core::watch::{Flight, Watcher};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    #[default]
    Waiting,
    /// The sim is open, but you're in a menu or loading.
    InMenus,
    Flying,
    /// The sim is open but its frames can't be timed.
    Blind,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub state: State,
    pub stutters: usize,
    pub since: Option<i64>,
    pub problem: Option<String>,
}

pub struct Tools {
    pub presentmon: PathBuf,
    pub simconnect: PathBuf,
}

pub struct Engine {
    pub status: Mutex<Status>,
    pub store: Mutex<Store>,
    pub flights: Mutex<Vec<Flight>>,
    /// Set to read the settings again soon, such as when the window opens.
    pub look: AtomicBool,
    pub quit: AtomicBool,
}

/// Not worth keeping below this.
const SHORTEST_MINUTES: f32 = 2.0;
const SAVE_EVERY: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(15 * 60);
/// How long out of the aircraft ends a flight.
const FLIGHT_OVER: Duration = Duration::from_secs(60);
/// How long to give the sim to answer before watching without it.
const GIVE_UP_ASKING: Duration = Duration::from_secs(300);

/// What to ask of PresentMon, in order. Full can see nothing for two reasons: it doesn't work on
/// this PC, or the sim was frozen while loading. So Basic only gets to stay after Full has had a
/// second chance.
const DEPTHS: [Depth; 4] = [Depth::Full, Depth::Basic, Depth::Full, Depth::Basic];
const NOTHING_SEEN: Duration = Duration::from_secs(20);

impl Engine {
    pub fn new(store: Store) -> Arc<Self> {
        let flights = store.flights();
        Arc::new(Engine { status: Mutex::default(), store: Mutex::new(store), flights: Mutex::new(flights), look: AtomicBool::new(true), quit: AtomicBool::new(false) })
    }

    fn set(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status.lock().unwrap());
    }

    fn record_settings(&self) {
        let now = settings::read();
        let _ = self.store.lock().unwrap().record(now);
    }

    fn keep(&self, flight: Flight) {
        if flight.minutes < SHORTEST_MINUTES {
            return;
        }
        let _ = self.store.lock().unwrap().save_flight(&flight);
        let mut all = self.flights.lock().unwrap();
        match all.iter_mut().find(|f| f.id == flight.id) {
            Some(f) => *f = flight,
            None => all.push(flight),
        }
    }

    /// Runs until the app quits. `landed` is told about each finished flight, `changed` about any news.
    pub fn run(self: &Arc<Self>, tools: &Tools, landed: impl Fn(&Flight), changed: impl Fn()) {
        let mut reader = processes::Reader::new();
        let mut looked: Option<Instant> = None;
        while !self.quit.load(Ordering::Relaxed) {
            let sim = processes::find_sim(&reader.read(None)).map(|p| p.pid);
            if let Some(pid) = sim {
                self.record_settings();
                self.watch(pid, &mut reader, tools, &landed, &changed);
                self.set(|s| *s = Status::default());
                looked = None; // the sim saves its settings as it closes
                changed();
                continue;
            }
            if self.look.swap(false, Ordering::Relaxed) || looked.is_none_or(|t| t.elapsed() > LOOK_EVERY) {
                self.record_settings();
                looked = Some(Instant::now());
                changed();
            }
            self.nap(5);
        }
    }

    fn nap(&self, secs: u64) {
        for _ in 0..secs * 2 {
            if self.quit.load(Ordering::Relaxed) || self.look.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// One run of the sim, which can hold several flights.
    fn watch(&self, pid: u32, reader: &mut processes::Reader, tools: &Tools, landed: &impl Fn(&Flight), changed: &impl Fn()) {
        let started = Instant::now();
        // The build's test has a pretend sim that never answers, so it doesn't wait five minutes.
        let patience = if std::env::var_os("WATCHDOG_TEST").is_some() { Duration::ZERO } else { GIVE_UP_ASKING };
        let link = SimLink::start(&tools.simconnect);
        let mut meter = Meter::new(pid, reader);
        let mut capture: Option<Capture> = None;
        let mut try_again = Instant::now();
        let (mut step, mut heard) = (0, Instant::now());
        let mut flight: Option<Watcher> = None;
        let (mut last_flying, mut saved) = (Instant::now(), Instant::now());
        let mut next = Instant::now();

        while !self.quit.load(Ordering::Relaxed) {
            next += Duration::from_secs(1);
            match next.checked_duration_since(Instant::now()) {
                Some(wait) => std::thread::sleep(wait),
                None => next = Instant::now(), // the PC slept, or was too busy to keep up
            }

            if capture.is_none() && !win::can_time_frames() {
                self.set(|s| s.problem = Some(explain("")));
            } else if capture.is_none() && Instant::now() >= try_again {
                match Capture::start(&tools.presentmon, pid, DEPTHS[step]) {
                    Ok(c) => {
                        capture = Some(c);
                        heard = Instant::now();
                    }
                    Err(e) => self.set(|s| s.problem = Some(format!("Couldn't start the frame timer: {e}"))),
                }
                try_again = Instant::now() + Duration::from_secs(30);
            }
            if let Some(why) = capture.as_mut().and_then(Capture::stopped) {
                capture = None;
                self.set(|s| s.problem = Some(explain(&why)));
            }

            let answer = link.answer();
            let Some(sample) = meter.sample(reader, answer.flying) else { break };
            let flying = answer.flying.unwrap_or(started.elapsed() > patience);
            if flying {
                last_flying = Instant::now();
                if flight.is_none() {
                    flight = Some(Watcher::new(win::unix_ms()));
                    saved = Instant::now();
                }
            }

            let frames: Vec<_> = capture.iter().flat_map(|c| c.frames.try_iter()).collect();
            let seen = !frames.is_empty();
            if seen && step != 1 {
                heard = Instant::now();
            } else if capture.is_some() && (seen || heard.elapsed() > NOTHING_SEEN) {
                step = (step + 1) % DEPTHS.len();
                capture = None;
                try_again = Instant::now();
            }
            if let Some(w) = &mut flight {
                w.aircraft(&answer.aircraft);
                frames.into_iter().for_each(|f| w.frame(f));
                w.sample(sample);
                if saved.elapsed() > SAVE_EVERY {
                    saved = Instant::now();
                    self.keep(w.so_far(win::unix_ms()));
                }
            }
            let before = self.status.lock().unwrap().state;
            let state = if capture.is_none() { State::Blind } else if flying { State::Flying } else { State::InMenus };
            self.set(|s| {
                s.state = state;
                s.stutters = flight.as_ref().map_or(0, Watcher::stutters);
                s.since = flight.as_ref().map(Watcher::id);
                if seen {
                    s.problem = None;
                }
            });
            if before != state {
                changed();
            }
            if last_flying.elapsed() > FLIGHT_OVER {
                if let Some(w) = flight.take() {
                    self.land(w, landed);
                    self.record_settings();
                    changed();
                }
            }
        }
        if let Some(w) = flight.take() {
            self.land(w, landed);
        }
    }

    fn land(&self, w: Watcher, landed: &impl Fn(&Flight)) {
        let f = w.finish(win::unix_ms());
        self.keep(f.clone());
        if f.minutes >= SHORTEST_MINUTES {
            landed(&f);
        }
    }
}

fn explain(why: &str) -> String {
    if !win::can_time_frames() || why.contains("access denied") {
        "Windows hasn't given permission to time the sim's frames yet.".into()
    } else if why.is_empty() {
        "The frame timer stopped. Trying again.".into()
    } else {
        // PresentMon also prints warnings that don't matter here.
        let error = why.lines().find_map(|l| l.trim().strip_prefix("error:")).unwrap_or("it didn't say why").trim();
        format!("The frame timer stopped: {error}")
    }
}

/// Tries every part on this PC and reports what worked. Used by the build's own check, and handy
/// when something isn't working on someone's PC. `pid` is any program that's drawing.
pub fn check(tools: &Tools, pid: Option<u32>) -> serde_json::Value {
    let mut reader = processes::Reader::new();
    let me = std::process::id();
    let pid = pid.unwrap_or(me);
    let began = Instant::now();
    let snapshot = settings::read();
    let settings_ms = began.elapsed().as_millis();
    let mut meter = Meter::new(pid, &mut reader);
    let (mut samples, mut cost) = (Vec::new(), 0.0);
    let mut timer = Vec::new();
    for depth in [Depth::Full, Depth::Basic] {
        let mut capture = Capture::start(&tools.presentmon, pid, depth);
        let mut frames = Vec::new();
        for _ in 0..6 {
            std::thread::sleep(Duration::from_secs(1));
            let t = win::now_ms();
            samples.extend(meter.sample(&mut reader, None));
            cost += win::now_ms() - t;
            if let Ok(c) = &capture {
                frames.extend(c.frames.try_iter());
            }
        }
        timer.push(serde_json::json!({
            "depth": format!("{depth:?}"),
            "stopped": capture.as_mut().map_or_else(|e| Some(e.to_string()), Capture::stopped),
            "header": capture.as_ref().map(|c| c.header.lock().unwrap().clone()).unwrap_or_default(),
            "frames": frames.len(),
            "last_frame": frames.last().map(|f| (f.t, f.ms, f.cpu, f.wait, f.gpu)),
            "clock_now": win::now_ms(),
        }));
    }
    let all = reader.read(Some(me));
    let mine = all.iter().find(|p| p.pid == me);
    serde_json::json!({
        "pid": pid,
        "can_time_frames": win::can_time_frames(),
        "simconnect_loads": crate::simlink::loads(&tools.simconnect),
        "settings": snapshot,
        "settings_ms": settings_ms,
        "samples": samples,
        "sample_ms": cost / 12.0,
        "timer": timer,
        "own_name": mine.map(|p| p.name.clone()),
        "own_cpu": mine.map(|p| p.cpu),
        "own_threads": mine.map(|p| p.threads.len()),
        "programs_running": all.len(),
    })
}

pub fn tools(folder: &Path) -> Tools {
    Tools { presentmon: folder.join("PresentMon.exe"), simconnect: folder.join("SimConnect.dll") }
}
