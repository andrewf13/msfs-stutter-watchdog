//! Runs PresentMon, Intel's open source frame timer, on the sim and reads what it prints.
//! It listens to events Windows already records, so nothing is added to the sim itself.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use watchdog_core::frames::{Frame, Reader};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, NORMAL_PRIORITY_CLASS};

const SESSION: &str = "StutterWatchdog";

pub struct Capture {
    child: Child,
    job: HANDLE,
    exe: std::path::PathBuf,
    pub frames: Receiver<Frame>,
    errors: Arc<Mutex<String>>,
    /// PresentMon's column names, for the --check report.
    pub header: Arc<Mutex<String>>,
}

// The job handle is only used from whichever thread owns the capture.
unsafe impl Send for Capture {}

/// How much to ask PresentMon for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// Each frame followed from the processor through the graphics card to the screen.
    Full,
    /// Only the processor's side. Works where Full sees nothing, such as a PC with no graphics card.
    Basic,
}

impl Capture {
    pub fn start(exe: &Path, pid: u32, depth: Depth) -> std::io::Result<Self> {
        let less: &[&str] = if depth == Depth::Basic { &["--no_track_gpu", "--no_track_display"] } else { &[] };
        let mut child = Command::new(exe)
            .args(less)
            .args(["--process_id", &pid.to_string(), "--output_stdout", "--no_console_stats", "--qpc_time_ms", "--no_track_input"])
            .args(["--session_name", SESSION, "--stop_existing_session", "--terminate_on_proc_exit"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS)
            .spawn()?;
        let job = leash(&child);
        // Room for a minute at 120 fps. If the reader ever falls behind, PresentMon waits.
        let (send, frames) = sync_channel(8000);
        let header = Arc::new(Mutex::new(String::new()));
        let seen = header.clone();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            let mut reader = Reader::default();
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let waiting = !reader.ready();
                let frame = reader.line(&line);
                if waiting && reader.ready() {
                    *seen.lock().unwrap() = line;
                }
                if frame.is_some_and(|f| send.send(f).is_err()) {
                    break;
                }
            }
        });
        let errors = Arc::new(Mutex::new(String::new()));
        let (said, err) = (errors.clone(), child.stderr.take().unwrap());
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = err.take(20_000).read_to_string(&mut text);
            *said.lock().unwrap() = text;
        });
        Ok(Capture { child, job, exe: exe.to_path_buf(), frames, errors, header })
    }

    /// PresentMon has given up. Its last words say why.
    pub fn stopped(&mut self) -> Option<String> {
        self.child.try_wait().ok().flatten()?;
        Some(self.errors.lock().unwrap().trim().to_string())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Asking a second PresentMon to end the session stops Windows recording. Killing the first
        // one on its own would leave Windows recording to nobody.
        let _ = Command::new(&self.exe)
            .args(["--terminate_existing_session", "--session_name", SESSION])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        let _ = self.child.kill();
        let _ = self.child.wait();
        unsafe { CloseHandle(self.job) };
    }
}

/// If the watchdog ever crashes, Windows closes PresentMon with it.
fn leash(child: &Child) -> HANDLE {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of_val(&info) as u32);
        AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
        job
    }
}
