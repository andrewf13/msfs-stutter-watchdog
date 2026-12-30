//! Small Windows helpers.

use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSidToSidW};
use windows_sys::Win32::Security::{CheckTokenMembership, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, WaitForSingleObject, INFINITE};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

/// The PC's high-resolution clock in milliseconds: the same one PresentMon stamps frames with.
pub fn now_ms() -> f64 {
    static FREQUENCY: OnceLock<f64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f) };
        f as f64
    });
    let mut c = 0;
    unsafe { QueryPerformanceCounter(&mut c) };
    c as f64 * 1000.0 / frequency
}

pub fn unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Windows lets these two groups time another program's frames.
const LOG_USERS: &str = "S-1-5-32-559";
const ADMINS: &str = "S-1-5-32-544";

pub fn can_time_frames() -> bool {
    member_of(LOG_USERS) || member_of(ADMINS)
}

fn member_of(group: &str) -> bool {
    unsafe {
        let mut sid: PSID = null_mut();
        if ConvertStringSidToSidW(wide(group).as_ptr(), &mut sid) == 0 {
            return false;
        }
        let mut yes = 0;
        let ok = CheckTokenMembership(null_mut(), sid, &mut yes);
        LocalFree(sid as _);
        ok != 0 && yes != 0
    }
}

fn my_sid() -> Option<String> {
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut buffer = [0u64; 32];
        let mut size = 0;
        let ok = GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), 256, &mut size);
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text: *mut u16 = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut text) == 0 {
            return None;
        }
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text as _);
        Some(out)
    }
}

/// Adds this user to Performance Log Users, once, with Windows' own permission prompt. It takes
/// effect at the next sign-in. The alternative, always running as administrator, is worse.
pub fn allow_timing() -> Result<(), String> {
    let me = my_sid().ok_or("Windows wouldn't say who's signed in.")?;
    // -Member takes a SID, so no name needs quoting. Already being a member is fine.
    let args = format!(
        "-NoProfile -NonInteractive -Command \"try {{ Add-LocalGroupMember -SID '{LOG_USERS}' -Member '{me}' -ErrorAction Stop }} catch [Microsoft.PowerShell.Commands.MemberExistsException] {{ }} catch {{ exit 1 }}\""
    );
    let (verb, file, args) = (wide("runas"), wide("powershell.exe"), wide(&args));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.lpDirectory = null();
        info.nShow = SW_HIDE as i32;
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            return Err("Permission wasn't given, so nothing changed.".into());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1;
        windows_sys::Win32::System::Threading::GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        if code == 0 { Ok(()) } else { Err("Windows wouldn't add the permission.".into()) }
    }
}
