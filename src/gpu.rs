//! Monitors NVIDIA dGPU runtime power state via sysfs without waking the GPU.

use anti_webui::prelude::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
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
            schedule_poll(status_path, sig);
        }
        sig
    })
}
