// tray-reveal: keeps every Windows 11 system tray icon visible.
//
// Windows stores one registry key per tray icon under
//   HKEY_CURRENT_USER\Control Panel\NotifyIconSettings\<id>
// A DWORD value `IsPromoted = 1` means "show on the taskbar". New icons start
// without it, so they land in the hidden overflow menu. This program sets it on
// every icon, then sleeps until Windows changes that key, and repeats.

// In release builds, don't open a console window (we run in the background).
// Debug builds (`cargo run`) keep the console so you can see what happens.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Registry::{
    RegNotifyChangeKeyValue, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, KEY_WRITE};

const ICONS_KEY: &str = r"Control Panel\NotifyIconSettings";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_NAME: &str = "tray-reveal";

const HELP: &str = "\
tray-reveal: keep every system tray icon visible

USAGE:
    tray-reveal              watch and show new icons as they appear
    tray-reveal --once       show all current icons, then exit
    tray-reveal --install    copy to %LOCALAPPDATA%\\tray-reveal, start at login, start now
    tray-reveal --uninstall  stop starting at login
    tray-reveal --help       this text

Log: %LOCALAPPDATA%\\tray-reveal\\tray-reveal.log";

fn main() {
    // `nth(1)` skips the program name; `as_deref` turns Option<String> into Option<&str>
    // so we can match it against string literals.
    let arg = std::env::args().nth(1);
    let result = match arg.as_deref() {
        None => watch(),
        Some("--once") => promote_all().map(|n| println!("{n} icon(s) changed")),
        Some("--install") => install(),
        Some("--uninstall") => uninstall(),
        Some("--help" | "-h") => {
            println!("{HELP}");
            Ok(())
        }
        Some(other) => {
            eprintln!("unknown option: {other}\n\n{HELP}");
            std::process::exit(2);
        }
    };

    if let Err(e) = result {
        log(&format!("error: {e}"));
        std::process::exit(1);
    }
}

/// Sets `IsPromoted = 1` on every tray icon that doesn't have it.
/// Returns how many icons were changed.
fn promote_all() -> io::Result<usize> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let icons = hkcu.open_subkey(ICONS_KEY)?;
    let mut changed = 0;

    for name in icons.enum_keys() {
        // An icon key can vanish between listing and opening it (an app was
        // uninstalled). `let ... else` skips that one instead of stopping.
        let Ok(name) = name else { continue };
        let Ok(icon) = icons.open_subkey_with_flags(&name, KEY_READ | KEY_WRITE) else {
            continue;
        };

        let promoted: u32 = icon.get_value("IsPromoted").unwrap_or(0);
        if promoted == 1 {
            continue;
        }

        icon.set_value("IsPromoted", &1u32)?;
        let exe: String = icon
            .get_value("ExecutablePath")
            .unwrap_or_else(|_| "<unknown program>".to_string());
        log(&format!("now visible: {exe}"));
        changed += 1;
    }
    Ok(changed)
}

/// Runs forever: show all icons, sleep until the registry key changes, repeat.
fn watch() -> io::Result<()> {
    log("started, watching tray icons");
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let icons = hkcu.open_subkey_with_flags(ICONS_KEY, KEY_NOTIFY)?;

    // A Windows "event" is a flag the OS can raise and a thread can wait on.
    // `unsafe` because we are calling raw C functions: Rust can't check them.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }

    loop {
        // Ask Windows to raise `event` on the next change to the key or any
        // subkey. It fires only once, so we ask again on every loop. Asking
        // *before* scanning means a change during the scan is not missed.
        let status = unsafe {
            RegNotifyChangeKeyValue(
                icons.raw_handle() as _,
                1, // watch subkeys too
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                event,
                1, // asynchronous: return now, signal the event later
            )
        };
        if status != 0 {
            unsafe { CloseHandle(event) };
            return Err(io::Error::from_raw_os_error(status as i32));
        }

        promote_all()?;

        // Sleep (using no CPU) until the event is raised.
        if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
            unsafe { CloseHandle(event) };
            return Err(io::Error::last_os_error());
        }

        // A new icon is written in several steps; give Windows a moment to
        // finish so we can read its program path. Our own writes also wake
        // us once, and that extra scan simply finds nothing to do.
        thread::sleep(Duration::from_millis(500));
    }
}

/// Copies this exe to %LOCALAPPDATA%\tray-reveal, registers it to start at
/// login, and starts it.
fn install() -> io::Result<()> {
    let target = data_dir().join("tray-reveal.exe");
    let current = std::env::current_exe()?;

    if current != target {
        fs::copy(&current, &target).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("could not copy to {} ({e}). Is tray-reveal already running? Stop it in Task Manager first.", target.display()),
            )
        })?;
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = hkcu.create_subkey(RUN_KEY)?;
    run.set_value(APP_NAME, &format!("\"{}\"", target.display()))?;

    std::process::Command::new(&target).spawn()?;
    println!("Installed to {} and started. It will start at every login.", target.display());
    Ok(())
}

/// Removes the start-at-login entry.
fn uninstall() -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run = hkcu.open_subkey_with_flags(RUN_KEY, KEY_WRITE)?;
    match run.delete_value(APP_NAME) {
        Ok(()) => println!("Removed from startup. If it's running now, end it in Task Manager."),
        Err(e) if e.kind() == io::ErrorKind::NotFound => println!("It wasn't set to start at login."),
        Err(e) => return Err(e),
    }
    Ok(())
}

/// %LOCALAPPDATA%\tray-reveal, created if missing.
fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(APP_NAME);
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Prints a line and appends it to the log file, so you can later see which
/// programs added tray icons.
fn log(msg: &str) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{}] {msg}", format_utc(secs));
    eprintln!("{line}");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(data_dir().join("tray-reveal.log")) {
        let _ = writeln!(f, "{line}");
    }
}

/// Formats Unix seconds as "YYYY-MM-DD HH:MM:SS UTC" without extra crates.
/// (Date math from Howard Hinnant's `civil_from_days` algorithm.)
fn format_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::format_utc;

    #[test]
    fn formats_known_dates() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_utc(951_782_400), "2000-02-29 00:00:00 UTC"); // leap day
        assert_eq!(format_utc(1_798_329_599), "2026-12-26 23:59:59 UTC");
    }
}
