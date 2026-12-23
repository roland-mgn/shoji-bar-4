//! Zero-idle-CPU watcher for official `pacman` transactions using Linux `inotify` + `poll`.
//!
//! Only watches `/var/lib/pacman` for `db.lck` while idle (`poll(..., -1)`, 0% CPU).
//! While `db.lck` exists, temporarily watches `/var/log/pacman.log` and `/var/cache/pacman/pkg`
//! to report live sync, download, install/upgrade/remove, and hook phases. Does NOT track AUR /
//! `makepkg` builds.

use crate::inotify::{add_watch, parse_inotify_events, rm_watch};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const PACMAN_DB_DIR: &str = "/var/lib/pacman";
const PACMAN_LOCK: &str = "/var/lib/pacman/db.lck";
const PACMAN_LOG: &str = "/var/log/pacman.log";
const PACMAN_CACHE: &str = "/var/cache/pacman/pkg";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PacmanStatus {
    pub run_id: u64,
    pub title: String,
    pub phase: String,
    pub compact_label: String,
    pub processed_pkgs: u32,
    pub downloaded_pkgs: u32,
    /// Never less than what has been downloaded or processed. `None` until it is known.
    pub total_pkgs: Option<u32>,
    /// All packages are in and the last hooks run.
    pub finishing: bool,
    pub completed: bool,
    pub aborted: bool,
}

#[derive(Clone, Debug)]
struct RunState {
    run_id: u64,
    title: String,
    phase: String,
    compact_label: String,
    processed_pkgs: u32,
    downloaded_pkgs: u32,
    total_pkgs: Option<u32>,
    /// A full upgrade started, whose packages are still to be counted.
    count_upgrades: bool,
    in_download_phase: bool,
    saw_transaction_complete: bool,
    saw_work: bool,
}

impl RunState {
    fn new(run_id: u64) -> Self {
        Self {
            run_id,
            title: "Package transaction".into(),
            phase: "Preparing transaction…".into(),
            compact_label: "pacman".into(),
            processed_pkgs: 0,
            downloaded_pkgs: 0,
            total_pkgs: None,
            count_upgrades: false,
            in_download_phase: false,
            saw_transaction_complete: false,
            saw_work: false,
        }
    }

    fn total(&self) -> Option<u32> {
        self.total_pkgs
            .map(|t| t.max(self.downloaded_pkgs).max(self.processed_pkgs))
    }

    /// "12/40", or "12" without a total.
    fn count(&self, n: u32) -> String {
        match self.total() {
            Some(t) => format!("{n}/{t}"),
            None => n.to_string(),
        }
    }

    fn snapshot(&self, completed: bool, aborted: bool) -> PacmanStatus {
        let (phase, compact_label) = if completed {
            let p = if self.processed_pkgs > 0 {
                let word = if self.processed_pkgs == 1 {
                    "package"
                } else {
                    "packages"
                };
                format!("Updated {} {word}", self.processed_pkgs)
            } else {
                "Package sync complete".into()
            };
            (p, "Done".into())
        } else {
            let label = if self.processed_pkgs > 0 && !self.saw_transaction_complete {
                self.count(self.processed_pkgs)
            } else if self.in_download_phase && self.downloaded_pkgs > 0 {
                format!("↓ {}", self.count(self.downloaded_pkgs))
            } else {
                self.compact_label.clone()
            };
            (self.phase.clone(), label)
        };
        PacmanStatus {
            run_id: self.run_id,
            title: self.title.clone(),
            phase,
            compact_label,
            processed_pkgs: self.processed_pkgs,
            downloaded_pkgs: self.downloaded_pkgs,
            total_pkgs: self.total(),
            finishing: self.saw_transaction_complete,
            completed,
            aborted,
        }
    }
}

fn title_for_command(cmd: &str) -> String {
    let tokens: Vec<&str> = cmd.split_whitespace().collect();
    let has_flag = |f: char| {
        tokens
            .iter()
            .any(|t| t.starts_with('-') && !t.starts_with("--") && t.contains(f))
    };
    if has_flag('S') && has_flag('u') {
        "System upgrade".into()
    } else if has_flag('S')
        && has_flag('y')
        && !tokens
            .iter()
            .any(|t| !t.starts_with('-') && *t != "pacman" && *t != "sudo")
    {
        "Syncing databases".into()
    } else if has_flag('S') {
        "Installing packages".into()
    } else if has_flag('R') {
        "Removing packages".into()
    } else if has_flag('U') {
        "Installing package".into()
    } else {
        "Package transaction".into()
    }
}

fn parse_log_line(line: &str, state: &mut RunState) {
    let Some(idx) = line.find("] ") else {
        return;
    };
    let rest = line[idx + 2..].trim();
    if let Some(cmd_raw) = rest.strip_prefix("[PACMAN] Running '") {
        let cmd = cmd_raw.trim_end_matches('\'');
        state.title = title_for_command(cmd);
        return;
    }
    if rest == "[PACMAN] synchronizing package lists" {
        state.phase = "Syncing package lists…".into();
        state.compact_label = "Sync".into();
        state.saw_work = true;
        return;
    }
    if rest == "[PACMAN] starting full system upgrade" {
        state.phase = "Downloading packages…".into();
        state.compact_label = "Get".into();
        state.count_upgrades = true;
        state.in_download_phase = true;
        state.saw_work = true;
        return;
    }
    if let Some(hook_raw) = rest.strip_prefix("[ALPM] running '") {
        let hook = hook_raw
            .split('\'')
            .next()
            .unwrap_or("hook")
            .trim_end_matches(".hook");
        state.phase = format!("Hook: {hook}");
        state.compact_label = "Hooks".into();
        state.in_download_phase = false;
        state.saw_work = true;
        return;
    }
    if rest == "[ALPM] transaction started" {
        state.phase = "Applying packages…".into();
        // Without a count of upgrades, what was downloaded for this is what there is to do.
        if state.total_pkgs.is_none() && state.downloaded_pkgs > 0 {
            state.total_pkgs = Some(state.downloaded_pkgs);
        }
        state.in_download_phase = false;
        state.saw_work = true;
        return;
    }
    if rest == "[ALPM] transaction completed" {
        state.phase = "Finalizing hooks…".into();
        state.compact_label = "Hooks".into();
        state.in_download_phase = false;
        state.saw_transaction_complete = true;
        state.saw_work = true;
        return;
    }
    for (prefix, verb) in [
        ("[ALPM] installed ", "Installing"),
        ("[ALPM] upgraded ", "Upgrading"),
        ("[ALPM] removed ", "Removing"),
        ("[ALPM] reinstalled ", "Reinstalling"),
        ("[ALPM] downgraded ", "Downgrading"),
    ] {
        if let Some(after) = rest.strip_prefix(prefix) {
            let pkg = after.split_whitespace().next().unwrap_or("package");
            state.processed_pkgs += 1;
            state.phase = format!("{verb} {pkg}");
            state.in_download_phase = false;
            state.saw_work = true;
            return;
        }
    }
}

/// How many packages an upgrade that just started has. It reads what `pacman` itself read, and
/// needs no lock.
fn pending_upgrades() -> Option<u32> {
    let out = std::process::Command::new("pacman")
        .arg("-Qu")
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    Some(count_upgrades(&String::from_utf8_lossy(&out.stdout))).filter(|n| *n > 0)
}

fn count_upgrades(listing: &str) -> u32 {
    listing
        .lines()
        .filter(|l| l.contains(" -> ") && !l.ends_with("[ignored]"))
        .count() as u32
}

fn short_pkg_name(filename: &str) -> String {
    let base = filename.strip_suffix(".part").unwrap_or(filename);
    let base = base.split(".pkg.tar").next().unwrap_or(base);
    // Strip trailing `-<ver>-<rel>-<arch>` (last 3 hyphen segments when present).
    let parts: Vec<&str> = base.split('-').collect();
    if parts.len() > 3 {
        parts[..parts.len() - 3].join("-")
    } else {
        base.to_owned()
    }
}

fn seed_run_from_log_tail(state: &mut RunState) -> u64 {
    let Ok(mut file) = File::open(PACMAN_LOG) else {
        return 0;
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let back = len.min(4096);
    if file.seek(SeekFrom::Start(len - back)).is_err() {
        return len;
    }
    let mut tail = String::new();
    let _ = file.read_to_string(&mut tail);
    // Pick up the most recent `[PACMAN] Running '...'` line so title is accurate even if written
    // milliseconds before `db.lck` appeared.
    if let Some(line) = tail
        .lines()
        .rev()
        .find(|l| l.contains("[PACMAN] Running '"))
    {
        parse_log_line(line, state);
    }
    len
}

fn read_new_lines(offset: &mut u64, state: &mut RunState) {
    let Ok(mut file) = File::open(PACMAN_LOG) else {
        return;
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len < *offset {
        *offset = 0;
    }
    if len == *offset || file.seek(SeekFrom::Start(*offset)).is_err() {
        return;
    }
    let mut buf = String::new();
    if file.read_to_string(&mut buf).is_err() {
        return;
    }
    if let Some(last_nl) = buf.rfind('\n') {
        for line in buf[..last_nl].lines() {
            parse_log_line(line, state);
        }
        *offset += (last_nl + 1) as u64;
    }
}

/// Spawns the `inotify`-backed `pacman` transaction watcher thread.
pub fn install(on_update: impl Fn(PacmanStatus) + Send + 'static) {
    if !Path::new(PACMAN_DB_DIR).is_dir() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("pacman-watch".into())
        .spawn(move || {
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
            if fd < 0 {
                return;
            }
            let db_wd = add_watch(
                fd,
                Path::new(PACMAN_DB_DIR),
                libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM,
            );
            if db_wd < 0 {
                unsafe { libc::close(fd) };
                return;
            }

            let mut run_id = 0u64;
            let mut active: Option<RunState> = None;
            let mut log_wd = -1i32;
            let mut cache_wd = -1i32;
            let mut log_offset = 0u64;
            let mut last_emitted: Option<PacmanStatus> = None;
            let mut buf = [0u8; 4096];

            let start_run = |run_id: &mut u64,
                             log_wd: &mut i32,
                             cache_wd: &mut i32,
                             log_offset: &mut u64|
             -> RunState {
                *run_id += 1;
                let mut st = RunState::new(*run_id);
                *log_offset = seed_run_from_log_tail(&mut st);
                *log_wd = add_watch(fd, Path::new(PACMAN_LOG), libc::IN_MODIFY);
                *cache_wd = add_watch(
                    fd,
                    Path::new(PACMAN_CACHE),
                    libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE,
                );
                st
            };

            if Path::new(PACMAN_LOCK).exists() {
                let st = start_run(&mut run_id, &mut log_wd, &mut cache_wd, &mut log_offset);
                let snap = st.snapshot(false, false);
                on_update(snap.clone());
                last_emitted = Some(snap);
                active = Some(st);
            }

            loop {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // Infinite sleep (-1) whenever no pacman transaction is active.
                let ret = unsafe { libc::poll(&mut pfd, 1, -1) };
                if ret < 0 {
                    if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if ret == 0 || (pfd.revents & libc::POLLIN) == 0 {
                    continue;
                }
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 {
                    continue;
                }
                let events = parse_inotify_events(&buf[..n as usize]);

                for (wd, name) in events {
                    if wd == cache_wd
                        && let Some(ref mut st) = active
                        && (name.ends_with(".pkg.tar.zst")
                            || name.ends_with(".pkg.tar.xz")
                            || name.ends_with(".part"))
                        && (st.in_download_phase || st.processed_pkgs == 0)
                    {
                        if !name.ends_with(".part") {
                            st.downloaded_pkgs += 1;
                        }
                        st.phase = format!("Downloading {}…", short_pkg_name(&name));
                        st.in_download_phase = true;
                        st.saw_work = true;
                    }
                }

                let lock_exists = Path::new(PACMAN_LOCK).exists();
                match (&mut active, lock_exists) {
                    (None, true) => {
                        let st =
                            start_run(&mut run_id, &mut log_wd, &mut cache_wd, &mut log_offset);
                        let snap = st.snapshot(false, false);
                        on_update(snap.clone());
                        last_emitted = Some(snap);
                        active = Some(st);
                    }
                    (Some(st), true) => {
                        read_new_lines(&mut log_offset, st);
                        if std::mem::take(&mut st.count_upgrades) {
                            st.total_pkgs = pending_upgrades();
                        }
                        let snap = st.snapshot(false, false);
                        if last_emitted.as_ref() != Some(&snap) {
                            on_update(snap.clone());
                            last_emitted = Some(snap);
                        }
                    }
                    (Some(st), false) => {
                        // Brief flush so post-transaction hooks written at lock removal are captured.
                        std::thread::sleep(std::time::Duration::from_millis(120));
                        read_new_lines(&mut log_offset, st);
                        rm_watch(fd, log_wd);
                        rm_watch(fd, cache_wd);
                        log_wd = -1;
                        cache_wd = -1;
                        let finished_ok =
                            st.saw_transaction_complete || st.processed_pkgs > 0 || st.saw_work;
                        let snap = st.snapshot(finished_ok, !finished_ok);
                        on_update(snap);
                        last_emitted = None;
                        active = None;
                    }
                    (None, false) => {}
                }
            }
            rm_watch(fd, log_wd);
            rm_watch(fd, cache_wd);
            unsafe { libc::close(fd) };
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_upgrade_transaction_and_hooks() {
        let mut st = RunState::new(1);
        parse_log_line(
            "[2026-12-21T10:38:57+0100] [PACMAN] Running 'pacman -Syu --needed -- cmake git'",
            &mut st,
        );
        assert_eq!(st.title, "System upgrade");

        parse_log_line(
            "[2026-12-21T10:38:57+0100] [PACMAN] synchronizing package lists",
            &mut st,
        );
        assert_eq!(st.compact_label, "Sync");

        parse_log_line(
            "[2026-12-21T10:39:28+0100] [ALPM] running '05-snap-pac-pre.hook'...",
            &mut st,
        );
        assert_eq!(st.compact_label, "Hooks");

        parse_log_line(
            "[2026-12-21T10:39:29+0100] [ALPM] upgraded cmake (4.5.1-1 -> 4.5.2-1.1)",
            &mut st,
        );
        assert_eq!(st.processed_pkgs, 1);
        assert_eq!(st.snapshot(false, false).compact_label, "1");
        assert!(st.saw_work);

        parse_log_line(
            "[2026-12-21T10:39:29+0100] [ALPM] transaction completed",
            &mut st,
        );
        assert!(st.saw_transaction_complete);

        let done = st.snapshot(true, false);
        assert!(done.completed);
        assert_eq!(done.compact_label, "Done");
        assert_eq!(done.phase, "Updated 1 package");
    }

    #[test]
    fn the_total_is_never_less_than_what_is_done() {
        let listing = "mesa 1-1 -> 2-1\nlinux 6-1 -> 7-1 [ignored]\nzlib 1-1 -> 1-2\n";
        assert_eq!(count_upgrades(listing), 2);
        let mut st = RunState::new(1);
        assert_eq!(st.snapshot(false, false).total_pkgs, None);
        st.total_pkgs = Some(2);
        st.downloaded_pkgs = 3;
        assert_eq!(st.snapshot(false, false).total_pkgs, Some(3));
        for n in 1..=4 {
            parse_log_line(&format!("[t] [ALPM] upgraded p{n} (1 -> 2)"), &mut st);
        }
        let snap = st.snapshot(false, false);
        assert_eq!(snap.total_pkgs, Some(4));
        assert_eq!(snap.compact_label, "4/4");
        assert_eq!(snap.phase, "Upgrading p4");
        assert!(!snap.finishing);
    }

    #[test]
    fn classifies_commands_and_shortens_pkg_names() {
        assert_eq!(
            title_for_command("pacman -S jre21-openjdk"),
            "Installing packages"
        );
        assert_eq!(title_for_command("pacman -Rns foo"), "Removing packages");
        assert_eq!(title_for_command("pacman -Sy"), "Syncing databases");
        assert_eq!(
            short_pkg_name("cmake-4.5.2-1.1-x86_64.pkg.tar.zst.part"),
            "cmake"
        );
        assert_eq!(
            short_pkg_name("git-lfs-3.8.1-1.1-x86_64.pkg.tar.zst"),
            "git-lfs"
        );
    }

    #[test]
    fn aborted_prompt_without_work_is_not_marked_completed() {
        let mut st = RunState::new(2);
        parse_log_line(
            "[2026-12-21T10:40:00+0100] [PACMAN] Running 'pacman -R foo'",
            &mut st,
        );
        assert!(!st.saw_work);
        assert!(!st.saw_transaction_complete);
        let aborted = st.snapshot(false, true);
        assert!(aborted.aborted);
        assert!(!aborted.completed);
    }
}
