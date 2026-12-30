//! Reads PresentMon's CSV, one line per frame the sim draws.

use std::collections::HashMap;

/// One frame. Times are milliseconds; `t` is on the same clock as the samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub t: f64,
    pub ms: f32,
    /// How long the sim worked on the frame before handing it over.
    pub cpu: f32,
    /// How long the sim then waited.
    pub wait: f32,
    /// How long the graphics card worked on it.
    pub gpu: f32,
}

struct Columns {
    t: usize,
    ms: Option<usize>,
    cpu: usize,
    wait: usize,
    gpu: Option<usize>,
    chain: usize,
}

/// Column names moved between PresentMon versions, so each is looked up by all its known names.
fn columns(header: &str) -> Option<Columns> {
    let names: Vec<&str> = header.trim().trim_start_matches('\u{feff}').split(',').collect();
    let find = |wanted: &[&str]| wanted.iter().find_map(|w| names.iter().position(|n| n == w));
    Some(Columns {
        t: names.iter().position(|n| n.starts_with("CPUStart"))?,
        ms: find(&["FrameTime", "MsBetweenAppStart"]),
        cpu: find(&["CPUBusy", "MsCPUBusy"])?,
        wait: find(&["CPUWait", "MsCPUWait"])?,
        gpu: find(&["GPUBusy", "MsGPUBusy"]),
        chain: find(&["SwapChainAddress"])?,
    })
}

/// Turns lines into frames. A popped-out instrument panel is a second window drawing its own
/// frames, so only the busiest one (the main view) is followed.
#[derive(Default)]
pub struct Reader {
    columns: Option<Columns>,
    main: String,
    counts: HashMap<String, u32>,
    rows: u32,
}

const RECOUNT: u32 = 600;

impl Reader {
    /// True once the header line has arrived and made sense.
    pub fn ready(&self) -> bool {
        self.columns.is_some()
    }

    pub fn line(&mut self, line: &str) -> Option<Frame> {
        let Some(c) = &self.columns else {
            self.columns = columns(line);
            return None;
        };
        let cells: Vec<&str> = line.trim().split(',').collect();
        let number = |i: usize| cells.get(i).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
        let chain = *cells.get(c.chain)?;
        let (t, cpu, wait) = (number(c.t)?, number(c.cpu)?, number(c.wait)?);
        let ms = c.ms.and_then(number).unwrap_or(cpu + wait);
        let gpu = c.gpu.and_then(number).unwrap_or(0.0);

        *self.counts.entry(chain.to_string()).or_default() += 1;
        self.rows += 1;
        if self.main.is_empty() {
            self.main = chain.to_string();
        } else if self.rows >= RECOUNT {
            if let Some((busiest, _)) = self.counts.iter().max_by_key(|(_, n)| **n) {
                self.main = busiest.clone();
            }
            self.counts.clear();
            self.rows = 0;
        }
        (chain == self.main && ms > 0.0).then_some(Frame { t, ms: ms as f32, cpu: cpu as f32, wait: wait as f32, gpu: gpu as f32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_column_styles() {
        for header in [
            "Application,ProcessID,SwapChainAddress,CPUStartQPCTime,FrameTime,CPUBusy,CPUWait,GPUBusy",
            "Application,ProcessID,SwapChainAddress,CPUStartQPCTimeInMs,MsBetweenAppStart,MsCPUBusy,MsCPUWait,MsGPUBusy",
        ] {
            let mut r = Reader::default();
            assert_eq!(r.line(header), None);
            assert!(r.ready());
            let f = r.line("FlightSimulator2024.exe,12,0x1,1000.5,33.4,30.1,3.3,20.0").unwrap();
            assert_eq!(f, Frame { t: 1000.5, ms: 33.4, cpu: 30.1, wait: 3.3, gpu: 20.0 });
        }
    }

    #[test]
    fn skips_what_it_cannot_read() {
        let mut r = Reader::default();
        assert_eq!(r.line("warning: something"), None);
        assert!(!r.ready());
        r.line("Application,ProcessID,SwapChainAddress,CPUStartTime,CPUBusy,CPUWait");
        assert_eq!(r.line("x,1,0x1,NA,1,1"), None);
        assert_eq!(r.line("x,1"), None);
        assert_eq!(r.line("x,1,0x1,5,1,2").unwrap().ms, 3.0);
    }

    #[test]
    fn follows_the_main_window_not_a_pop_out() {
        let mut r = Reader::default();
        r.line("Application,ProcessID,SwapChainAddress,CPUStartTime,FrameTime,CPUBusy,CPUWait");
        r.line("x,1,0xPOP,0,100,50,50");
        for i in 0..700 {
            r.line(&format!("x,1,0xMAIN,{i},16,10,6"));
        }
        assert!(r.line("x,1,0xMAIN,800,16,10,6").is_some());
        assert!(r.line("x,1,0xPOP,801,100,50,50").is_none());
    }
}
