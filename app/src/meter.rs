//! One reading a second of what the whole PC is doing.

use crate::processes::{self, Process};
use crate::win::wide;
use std::ptr::{null, null_mut};
use watchdog_core::diagnose::Sample;
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const PDH_MORE_DATA: u32 = 0x800007D2;
/// Lets a reading go past 100%, as processor speed does when it boosts.
const PDH_FMT_NOCAP100: u32 = 0x8000;

/// Windows' own performance counters, the ones Task Manager and Performance Monitor use.
struct Counters {
    query: isize,
    clock: Option<isize>,
    dpc: Option<isize>,
    disk: Option<isize>,
    vram: Option<isize>,
}

impl Counters {
    fn new() -> Self {
        let mut query = 0isize;
        unsafe { PdhOpenQueryW(null(), 0, &mut query as *mut _ as *mut _) };
        let add = |path: &str| {
            let mut counter = 0isize;
            let status = unsafe { PdhAddEnglishCounterW(query as _, wide(path).as_ptr(), 0, &mut counter as *mut _ as *mut _) };
            (status == 0).then_some(counter)
        };
        let out = Counters {
            query,
            clock: add(r"\Processor Information(_Total)\% Processor Performance"),
            dpc: add(r"\Processor Information(_Total)\% DPC Time"),
            disk: add(r"\PhysicalDisk(_Total)\Avg. Disk sec/Read"),
            vram: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
        };
        out.collect();
        out
    }

    fn collect(&self) {
        unsafe { PdhCollectQueryData(self.query as _) };
    }

    fn value(&self, counter: Option<isize>) -> f64 {
        let Some(counter) = counter else { return 0.0 };
        unsafe {
            let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
            let status = PdhGetFormattedCounterValue(counter as _, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, null_mut(), &mut v);
            if status == 0 && v.CStatus <= 1 { v.Anonymous.doubleValue } else { 0.0 }
        }
    }

    /// The largest of several, such as one graphics card among two.
    fn largest(&self, counter: Option<isize>) -> f64 {
        let Some(counter) = counter else { return 0.0 };
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            if PdhGetFormattedCounterArrayW(counter as _, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut()) != PDH_MORE_DATA {
                return 0.0;
            }
            let mut buffer = vec![0u64; size as usize / 8 + 1];
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter as _, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
                return 0.0;
            }
            (0..count as usize).map(|i| (*items.add(i)).FmtValue.Anonymous.doubleValue).fold(0.0, f64::max)
        }
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query as _) };
    }
}

pub struct Meter {
    pid: u32,
    counters: Counters,
    vram_total_mb: f32,
    last: (f64, Vec<Process>),
}

impl Meter {
    pub fn new(pid: u32, reader: &mut processes::Reader) -> Self {
        Meter { pid, counters: Counters::new(), vram_total_mb: crate::settings::graphics_memory_mb(), last: (crate::win::now_ms(), reader.read(Some(pid))) }
    }

    /// None once the sim has gone.
    pub fn sample(&mut self, reader: &mut processes::Reader, flying: Option<bool>) -> Option<Sample> {
        let t = crate::win::now_ms();
        let all = reader.read(Some(self.pid));
        all.iter().find(|p| p.pid == self.pid)?;
        let used = processes::between(&self.last.1, &all, ((t - self.last.0) / 1000.0).max(0.1), self.pid);
        self.last = (t, all);
        self.counters.collect();
        let mut memory: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        memory.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        unsafe { GlobalMemoryStatusEx(&mut memory) };
        let mb = |b: u64| b as f32 / 1_048_576.0;
        Some(Sample {
            t,
            flying,
            focused: foreground() == self.pid,
            sim_cores: used.cores,
            sim_thread: used.busiest_thread,
            sim_faults: used.faults,
            sim_read_mb: used.read_mb,
            clock: self.counters.value(self.counters.clock) as f32,
            dpc: self.counters.value(self.counters.dpc) as f32,
            disk_ms: self.counters.value(self.counters.disk) as f32 * 1000.0,
            ram_free_mb: mb(memory.ullAvailPhys),
            commit: (1.0 - memory.ullAvailPageFile as f32 / memory.ullTotalPageFile.max(1) as f32) * 100.0,
            vram_mb: (self.counters.largest(self.counters.vram) / 1_048_576.0) as f32,
            vram_total_mb: self.vram_total_mb,
            others: used.others,
        })
    }
}

fn foreground() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid
}
