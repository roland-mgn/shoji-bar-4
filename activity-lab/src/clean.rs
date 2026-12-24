//! Where the lab keeps its files, and how nothing of it stays.
//!
//! A second process, the janitor, waits at the other end of a pipe. However the lab ends, also by
//! `SIGKILL`, the pipe closes and the janitor cleans up. It has the lock file open until it is done,
//! so the next lab can't start in the middle of that.

use crate::bar;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// In the environment of every program the lab starts, for the janitor to find them.
pub const MARK: &str = "ACTIVITY_LAB";
/// The name of the silent microphone.
pub const MICROPHONE: &str = "activity_lab_mic";
/// The ids of downloads the bar is told of, far from those a browser gives.
pub const FIRST_DOWNLOAD: i64 = 910_000_000;

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

/// The one folder that is deleted with all that is in it.
pub fn base() -> PathBuf {
    std::env::temp_dir().join(format!("activity-lab-{}", uid()))
}

/// Makes the folder, which has to be the user's own and no link to somewhere else.
pub fn make_base() -> Result<PathBuf, String> {
    let dir = base();
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => Ok(dir),
        Err(_) if is_our_folder(&dir) => Ok(dir),
        Err(e) => Err(format!("{} can't be used: {e}", dir.display())),
    }
}

fn is_our_folder(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == uid())
}

/// Whether `path` is something the lab may delete: a plain path strictly inside its folder.
fn is_inside(path: &Path) -> bool {
    use std::path::Component;
    path.strip_prefix(base()).is_ok_and(|rest| {
        rest.components().next().is_some()
            && rest.components().all(|c| matches!(c, Component::Normal(_)))
    })
}

/// Deletes a folder of the lab.
pub fn remove(path: &Path) {
    if is_inside(path) && is_our_folder(&base()) {
        let _ = fs::remove_dir_all(path);
    }
}

// ---------------------------------------------------------------------------
// The one file outside: what Zen downloaded
// ---------------------------------------------------------------------------

fn tokens_file() -> PathBuf {
    base().join("zen-downloads")
}

/// Notes a name before Zen can make a file of it.
pub fn note_zen_file(name: &str) -> Result<(), String> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(tokens_file())
        .and_then(|mut f| writeln!(f, "{name}"))
        .map_err(|e| e.to_string())
}

pub fn downloads_folder() -> Option<PathBuf> {
    let out = Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok()?;
    let dir = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    dir.is_dir().then_some(dir)
}

/// Whether a file is the download `name`, or the part of it that has come. The name has 16 random
/// digits in it, which nothing else has.
fn is_zen_file(file: &str, name: &str) -> bool {
    let Some((stem, _)) = name.rsplit_once('.') else {
        return false;
    };
    let token = stem.strip_prefix("activity-lab-").unwrap_or("");
    token.len() == 16
        && token.bytes().all(|b| b.is_ascii_hexdigit())
        && (file == name || (file.contains(stem) && file.ends_with(".part")))
}

pub fn remove_zen_file(name: &str) {
    let Some(dir) = downloads_folder() else {
        return;
    };
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        if is_zen_file(&f.file_name().to_string_lossy(), name)
            && f.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = fs::remove_file(f.path());
        }
    }
}

// ---------------------------------------------------------------------------
// Downloads the bar was told of
// ---------------------------------------------------------------------------

/// The next id for a download, noted for the janitor.
pub fn next_download() -> i64 {
    use std::sync::Mutex;
    static NEXT: Mutex<i64> = Mutex::new(FIRST_DOWNLOAD);
    let mut next = NEXT.lock().unwrap();
    *next += 1;
    let _ = fs::write(base().join("last-download"), next.to_string());
    *next
}

/// Has the bar forget a download, whatever state it is in.
pub fn forget_download(id: i64) {
    let _ = bar::send_json(
        "browser-download",
        &serde_json::json!({"download": {"id": id, "state": "interrupted", "error": "USER_CANCELED"}}),
    );
}

// ---------------------------------------------------------------------------
// Programs
// ---------------------------------------------------------------------------

/// A program of the lab: found by the janitor, and not taken for something else by the bar.
pub fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy();
        // The bar reads from these which AI started a build, and cargo's own would change it.
        if ["CLAUDE", "CODEX", "CARGO", "RUST"]
            .iter()
            .any(|p| k.starts_with(p))
        {
            c.env_remove(&*k);
        }
    }
    c.env(MARK, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    unsafe {
        c.pre_exec(|| {
            // Started from a script, the lab may have been told to ignore Ctrl+C, and what it
            // starts would do so too.
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    c
}

/// Asks a program and all it started to end, and makes them if they don't.
pub fn end(child: &mut Child, signal: i32) {
    let group = child.id() as i32;
    unsafe { libc::kill(-group, signal) };
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(2) {
        if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    unsafe { libc::kill(-group, libc::SIGKILL) };
    let _ = child.wait();
}

fn marked_processes() -> Vec<i32> {
    let me = std::process::id() as i32;
    let mark = format!("{MARK}=1");
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| *pid != me)
        .filter(|pid| {
            fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|raw| raw.split(|b| *b == 0).any(|v| v == mark.as_bytes()))
        })
        .collect()
}

fn end_marked() {
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        let left = marked_processes();
        if left.is_empty() {
            return;
        }
        for pid in left {
            unsafe { libc::kill(pid, signal) };
        }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Takes away the silent microphone.
pub fn unload_microphone() {
    let Ok(out) = Command::new("pactl")
        .args(["list", "short", "modules"])
        .output()
    else {
        return;
    };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.contains(&format!("sink_name={MICROPHONE}"))
            && let Some(id) = line.split_whitespace().next()
        {
            let _ = Command::new("pactl").args(["unload-module", id]).status();
        }
    }
}

/// Undoes all the lab ever does, whether it did it or not.
fn sweep() {
    end_marked();
    unload_microphone();
    bar::take_back_all();
    let dir = base();
    if !is_our_folder(&dir) {
        return;
    }
    let last = fs::read_to_string(dir.join("last-download"))
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(FIRST_DOWNLOAD);
    for id in FIRST_DOWNLOAD + 1..=last.min(FIRST_DOWNLOAD + 500) {
        forget_download(id);
    }
    for name in fs::read_to_string(tokens_file()).unwrap_or_default().lines() {
        remove_zen_file(name);
    }
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// The lock and the janitor
// ---------------------------------------------------------------------------

fn lock_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("activity-lab.lock")
}

fn open_lock() -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(lock_path())
}

fn try_lock(f: &File) -> bool {
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Holds the lab open. The janitor cleans up when it is dropped, or when the process is gone.
pub struct Guard {
    janitor: Child,
}

impl Drop for Guard {
    fn drop(&mut self) {
        drop(self.janitor.stdin.take());
        let _ = self.janitor.wait();
    }
}

/// Sweeps what an earlier lab may have left and starts the janitor. Fails if a lab runs already.
pub fn start() -> Result<Guard, String> {
    let lock = open_lock().map_err(|e| e.to_string())?;
    // A janitor may still be at it.
    let since = Instant::now();
    while !try_lock(&lock) {
        if since.elapsed() > Duration::from_secs(4) {
            return Err("Activity Lab is open already".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    sweep();
    make_base()?;
    let _ = lock.set_len(0);
    let _ = (&lock).write_all(std::process::id().to_string().as_bytes());
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(me);
    c.arg("janitor")
        .stdin(Stdio::piped())
        // The same open file, and so the same lock.
        .stdout(Stdio::from(lock))
        .stderr(Stdio::null());
    unsafe {
        c.pre_exec(|| {
            // Out of reach of the terminal's Ctrl+C.
            libc::setsid();
            Ok(())
        });
    }
    let janitor = c.spawn().map_err(|e| e.to_string())?;
    Ok(Guard { janitor })
}

/// The janitor's whole life.
pub fn janitor() {
    let mut nothing = [0u8; 16];
    while std::io::stdin().read(&mut nothing).is_ok_and(|n| n > 0) {}
    sweep();
}

/// Ends the lab that runs, if any, and waits until all is clean.
pub fn stop() -> Result<(), String> {
    let mut lock = open_lock().map_err(|e| e.to_string())?;
    if !try_lock(&lock) {
        let mut pid = String::new();
        let _ = lock.read_to_string(&mut pid);
        let pid: i32 = pid.trim().parse().map_err(|_| "Can't tell which one runs")?;
        let is_lab = fs::read_to_string(format!("/proc/{pid}/comm"))
            .is_ok_and(|c| c.trim() == "activity-lab");
        if pid > 1 && is_lab {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let since = Instant::now();
        while !try_lock(&lock) {
            if since.elapsed() > Duration::from_secs(15) {
                return Err("It doesn't end".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    sweep();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_inside_the_folder_may_go() {
        let b = base();
        assert!(is_inside(&b.join("cargo")));
        assert!(is_inside(&b.join("files-1/a.bmp")));
        assert!(!is_inside(&b));
        assert!(!is_inside(&b.join("../home")));
        assert!(!is_inside(Path::new("/")));
        assert!(!is_inside(Path::new("/tmp/activity-lab-10000/x")));
        assert!(!is_inside(Path::new("cargo")));
    }

    #[test]
    fn only_the_very_download_is_deleted() {
        let name = "activity-lab-0123456789abcdef.bin";
        assert!(is_zen_file(name, name));
        assert!(is_zen_file("activity-lab-0123456789abcdef.Xy12.bin.part", name));
        assert!(!is_zen_file("activity-lab-0123456789abcdee.bin", name));
        assert!(!is_zen_file("activity-lab-0123456789abcdef.bin.txt", name));
        assert!(!is_zen_file("holiday.part", name));
        // Something wrong in the note never matches a file.
        assert!(!is_zen_file("a.part", ""));
        assert!(!is_zen_file("a.part", ".bin"));
        assert!(!is_zen_file("letter.pdf", "letter.pdf"));
    }
}
