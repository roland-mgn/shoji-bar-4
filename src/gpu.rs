//! Monitors NVIDIA dGPU runtime power state via sysfs without waking the GPU.

use anti_webui::prelude::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

thread_local! {
    static ACTIVE: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
}

/// Finds `/sys/class/drm/cardN/device/power/runtime_status` for the NVIDIA GPU (`0x10de`).
fn find_nvidia_status_path() -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let suffix = &name["card".len()..];
        if suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let card_dir = entry.path();
        let Ok(vendor) = std::fs::read_to_string(card_dir.join("device/vendor")) else {
            continue;
        };
        if vendor.trim().eq_ignore_ascii_case("0x10de") {
            let status_path = card_dir.join("device/power/runtime_status");
            if status_path.exists() {
                return Some(status_path);
            }
        }
    }
    None
}

fn read_active(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|s| s.trim() == "active")
        .unwrap_or(false)
}

fn schedule_poll(status_path: PathBuf, active: Signal<bool>) {
    set_timeout(Duration::from_secs(3), move || {
        if !active.is_alive() {
            return;
        }
        let now = read_active(&status_path);
        if active.get_untracked() != now {
            active.set(now);
            if !now {
                note_idle_holders();
            }
        }
        schedule_poll(status_path, active);
    });
}

/// Reactive flag that is `true` while the NVIDIA dGPU is awake (`runtime_status == "active"`).
pub fn nvidia_active() -> Signal<bool> {
    ACTIVE.with(|cell| {
        if let Some(sig) = cell.get().filter(|s| s.is_alive()) {
            return sig;
        }
        let path = find_nvidia_status_path();
        let initial = path.as_deref().is_some_and(read_active);
        let (sig, _) = create_root(|| signal(initial));
        cell.set(Some(sig));
        if let Some(status_path) = path {
            if !initial {
                note_idle_holders();
            }
            schedule_poll(status_path, sig);
        }
        sig
    })
}

/// Whether it is awake right now, for other threads than the UI's.
pub fn is_awake() -> bool {
    find_nvidia_status_path().is_some_and(|p| read_active(&p))
}

/// The processes that have the card open, as far as they are the user's. Doesn't wake it.
pub fn holders() -> HashSet<u32> {
    let me = std::process::id();
    let is_card = |link: PathBuf| {
        link.to_str()
            .and_then(|l| l.strip_prefix("/dev/nvidia"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|p| Some((p.file_name().to_str()?.parse::<u32>().ok()?, p.path())))
        .filter(|(pid, _)| *pid != me)
        .filter(|(_, path)| {
            std::fs::read_dir(path.join("fd")).is_ok_and(|fds| {
                fds.flatten()
                    .any(|fd| std::fs::read_link(fd.path()).is_ok_and(is_card))
            })
        })
        .map(|(pid, _)| pid)
        .collect()
}

static IDLE: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

/// Some programs always have the card open and do nothing with it. They are who has it open while
/// it sleeps.
fn note_idle_holders() {
    std::thread::spawn(|| {
        let holders = holders();
        *IDLE.lock().unwrap() = Some(holders);
    });
}

pub fn idle_holders() -> HashSet<u32> {
    IDLE.lock().unwrap().clone().unwrap_or_default()
}

/// What the card is called, "RTX 5060". The driver keeps that in a file, so it stays asleep.
pub fn name() -> String {
    thread_local! {
        static NAME: std::cell::OnceCell<String> = const { std::cell::OnceCell::new() };
    }
    NAME.with(|n| {
        n.get_or_init(|| {
            std::fs::read_dir("/proc/driver/nvidia/gpus")
                .into_iter()
                .flatten()
                .flatten()
                .find_map(|e| std::fs::read_to_string(e.path().join("information")).ok())
                .as_deref()
                .and_then(short_name)
                .unwrap_or_else(|| "NVIDIA".into())
        })
        .clone()
    })
}

fn short_name(information: &str) -> Option<String> {
    let model = information
        .lines()
        .find_map(|l| l.strip_prefix("Model:"))?
        .trim();
    let short = model
        .trim_start_matches("NVIDIA ")
        .trim_start_matches("GeForce ")
        .trim_end_matches(" GPU")
        .trim_end_matches(" Laptop");
    (!short.is_empty()).then(|| short.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_has_a_short_name() {
        let of = |m: &str| short_name(&format!("Model: \t\t {m}\nIRQ:   \t\t 144\n"));
        assert_eq!(
            of("NVIDIA GeForce RTX 5060 Laptop GPU").as_deref(),
            Some("RTX 5060")
        );
        assert_eq!(of("NVIDIA RTX A2000").as_deref(), Some("RTX A2000"));
        assert_eq!(short_name("IRQ: 1"), None);
    }
}
