//! Every running program and what it's using, from one call to Windows.

use std::collections::HashMap;
use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};

#[derive(Clone, Debug, Default)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    /// Processor time so far, in seconds.
    pub cpu: f64,
    pub threads: Vec<(u32, f64)>,
    pub hard_faults: u32,
    pub read_bytes: u64,
}

/// Only the parts of SYSTEM_PROCESS_INFORMATION used here, by their place in the 64-bit layout.
/// The app's --check run compares them with this process's own numbers.
mod at {
    pub const THREADS: usize = 4;
    pub const HARD_FAULTS: usize = 16;
    pub const USER: usize = 40;
    pub const KERNEL: usize = 48;
    pub const NAME_LEN: usize = 56;
    pub const NAME_PTR: usize = 64;
    pub const PID: usize = 80;
    pub const READ_BYTES: usize = 232;
    pub const FIRST_THREAD: usize = 256;
    pub const THREAD_SIZE: usize = 80;
    pub const THREAD_ID: usize = 48;
}

const TICKS: f64 = 10_000_000.0;

pub struct Reader {
    buffer: Vec<u64>,
}

impl Reader {
    pub fn new() -> Self {
        Reader { buffer: vec![0; 64 * 1024] }
    }

    /// Threads are listed only for `detail`, which saves a lot of copying.
    pub fn read(&mut self, detail: Option<u32>) -> Vec<Process> {
        loop {
            let size = (self.buffer.len() * 8) as u32;
            let mut needed = 0u32;
            let status = unsafe { NtQuerySystemInformation(SystemProcessInformation, self.buffer.as_mut_ptr().cast(), size, &mut needed) };
            if status == 0 {
                break;
            }
            // Too small: grow with room to spare, as programs start all the time.
            if needed <= size || needed > 256 << 20 {
                return Vec::new();
            }
            self.buffer.resize(needed as usize / 8 + 16 * 1024, 0);
        }
        let base = self.buffer.as_ptr().cast::<u8>();
        let bytes = self.buffer.len() * 8;
        let mut out = Vec::with_capacity(300);
        let mut offset = 0usize;
        while offset + at::FIRST_THREAD <= bytes {
            // Safe: Windows filled the buffer, and every read is inside this entry.
            unsafe {
                let p = base.add(offset);
                let u32_at = |i: usize| p.add(i).cast::<u32>().read_unaligned();
                let u64_at = |i: usize| p.add(i).cast::<u64>().read_unaligned();
                let pid = u64_at(at::PID) as u32;
                let len = p.add(at::NAME_LEN).cast::<u16>().read_unaligned() as usize / 2;
                let name = u64_at(at::NAME_PTR) as *const u16;
                let name = if name.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(name, len)) };
                let mut threads = Vec::new();
                if detail == Some(pid) {
                    for i in 0..u32_at(at::THREADS) as usize {
                        let t = at::FIRST_THREAD + i * at::THREAD_SIZE;
                        if offset + t + at::THREAD_SIZE > bytes {
                            break;
                        }
                        threads.push((u64_at(t + at::THREAD_ID) as u32, (u64_at(t) + u64_at(t + 8)) as f64 / TICKS));
                    }
                }
                out.push(Process {
                    pid,
                    name,
                    cpu: (u64_at(at::USER) + u64_at(at::KERNEL)) as f64 / TICKS,
                    threads,
                    hard_faults: u32_at(at::HARD_FAULTS),
                    read_bytes: u64_at(at::READ_BYTES),
                });
                match u32_at(0) {
                    0 => break,
                    next => offset += next as usize,
                }
            }
        }
        out
    }
}

pub const SIMS: &[&str] = &["FlightSimulator2024.exe", "FlightSimulator.exe"];

pub fn find_sim(all: &[Process]) -> Option<&Process> {
    all.iter().find(|p| SIMS.iter().any(|s| s.eq_ignore_ascii_case(&p.name)))
}

/// The difference between two readings, per second.
#[derive(Debug, Default)]
pub struct Use {
    pub cores: f32,
    pub busiest_thread: f32,
    pub faults: f32,
    pub read_mb: f32,
    /// Busiest other programs, in cores.
    pub others: Vec<(String, f32)>,
}

pub fn between(old: &[Process], new: &[Process], secs: f64, sim: u32) -> Use {
    let old: HashMap<u32, &Process> = old.iter().map(|p| (p.pid, p)).collect();
    let mut out = Use::default();
    let mut others: HashMap<&str, f64> = HashMap::new();
    for p in new.iter().filter(|p| p.pid != 0) {
        // A process that's new since last time used all its time in this second.
        let before = old.get(&p.pid).filter(|o| o.name == p.name && o.cpu <= p.cpu);
        let cores = (p.cpu - before.map_or(0.0, |o| o.cpu)) / secs;
        if p.pid == sim {
            let Some(b) = before else { continue };
            let threads: HashMap<u32, f64> = b.threads.iter().copied().collect();
            out.cores = cores as f32;
            out.busiest_thread = p.threads.iter().map(|(id, cpu)| (cpu - threads.get(id).unwrap_or(cpu)) / secs).fold(0.0, f64::max).min(1.0) as f32;
            out.faults = (p.hard_faults.wrapping_sub(b.hard_faults) as f64 / secs) as f32;
            out.read_mb = (p.read_bytes.saturating_sub(b.read_bytes) as f64 / secs / 1e6) as f32;
        } else {
            *others.entry(&p.name).or_default() += cores;
        }
    }
    let mut others: Vec<(String, f32)> = others.into_iter().filter(|o| o.1 >= 0.1).map(|(n, c)| (tidy(n), c as f32)).collect();
    others.sort_by(|a, b| b.1.total_cmp(&a.1));
    others.truncate(4);
    out.others = others;
    out
}

/// A few Windows programs whose file names mean nothing to most people.
fn tidy(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "msmpeng.exe" => "Windows Defender".into(),
        "searchindexer.exe" | "searchprotocolhost.exe" => "Windows Search indexing".into(),
        "tiworker.exe" | "trustedinstaller.exe" | "mousocoreworker.exe" => "Windows Update".into(),
        "compattelrunner.exe" => "Windows telemetry".into(),
        "dwm.exe" => "Windows desktop (dwm)".into(),
        "system" => "Windows (System)".into(),
        "msedgewebview2.exe" => "Edge WebView".into(),
        _ => name.strip_suffix(".exe").unwrap_or(name).to_string(),
    }
}
