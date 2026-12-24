//! What makes each kind of activity.

pub mod ai;
pub mod capture;
pub mod cargo;
pub mod copy;
pub mod download;
pub mod gpu;
pub mod notify;
pub mod player;
pub mod scripted;

use std::process::Command;

/// Whether a program is there to be started.
pub fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Starts a program, or says that it isn't there.
pub fn spawn(c: &mut Command) -> Result<std::process::Child, String> {
    c.spawn()
        .map_err(|e| format!("{} doesn't start: {e}", c.get_program().to_string_lossy()))
}
