//! Starting what was downloaded or built.

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Whether opening this file runs it: an AppImage, or a program or script that may be run.
pub fn runs(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let mut head = [0u8; 4];
    let read = fs::File::open(path).and_then(|mut f| f.read(&mut head));
    let elf = head == *b"\x7fELF";
    let script = head.starts_with(b"#!");
    if read.is_err() {
        return false;
    }
    let app_image = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"));
    // On some disks everything may be run, so what is in it counts too.
    (app_image && elf) || (meta.permissions().mode() & 0o111 != 0 && (elf || script))
}

/// Runs a file that [`runs`], in its own folder. An AppImage is allowed to be run first.
pub fn run(path: &Path) {
    if let Ok(meta) = fs::metadata(path)
        && meta.permissions().mode() & 0o100 == 0
    {
        let mut mode = meta.permissions();
        mode.set_mode(mode.mode() | 0o100);
        if let Err(e) = fs::set_permissions(path, mode) {
            eprintln!("shoji-bar-4: can't make {} run: {e}", path.display());
        }
    }
    let mut command = Command::new(path);
    if let Some(folder) = path.parent() {
        command.current_dir(folder);
    }
    start(command);
}

/// Runs a program in a new terminal that stays when it ends, in `folder`.
pub fn run_in_terminal(program: &Path, folder: &Path) {
    match TERMINALS.iter().find(|t| in_path(t.0).is_some()) {
        Some((name, options, last)) => {
            let mut command = Command::new(name);
            command
                .args(
                    options
                        .iter()
                        .map(|o| o.replace("{}", &folder.to_string_lossy())),
                )
                .args(*last)
                .arg(program)
                .current_dir(folder);
            start(command);
        }
        None => run(program),
    }
}

type Terminal = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// How each is told to stay, where to be and what to run.
const TERMINALS: &[Terminal] = &[
    (
        "ghostty",
        &["--wait-after-command=true", "--working-directory={}"],
        &["-e"],
    ),
    ("kitty", &["--hold", "--directory={}"], &[]),
    (
        "alacritty",
        &["--hold", "--working-directory", "{}"],
        &["-e"],
    ),
    ("foot", &["--hold", "--working-directory={}"], &[]),
    ("konsole", &["--hold", "--workdir", "{}"], &["-e"]),
];

fn in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Starts something of its own, which goes on when the bar ends.
fn start(mut command: Command) {
    command.stdin(Stdio::null()).process_group(0);
    match command.spawn() {
        // Someone has to wait for it, or it stays as a zombie.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("shoji-bar-4: can't start {command:?}: {e}"),
    }
}

/// What a click on a program that was built does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Built {
    Run,
    /// It is this bar, which ShojiWM starts again when it ends.
    Restart,
    /// It is this bar in another place. A second one next to it helps nobody.
    Nothing,
}

pub fn built(program: &Path) -> Built {
    std::env::current_exe().map_or(Built::Run, |me| compare(program, &me))
}

fn compare(program: &Path, me: &Path) -> Built {
    // Once a build has replaced it, the running one is "… (deleted)".
    let me = me.to_string_lossy();
    let me = Path::new(me.trim_end_matches(" (deleted)"));
    if program == me {
        Built::Restart
    } else if program.file_name() == me.file_name() {
        Built::Nothing
    } else {
        Built::Run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_programs_run() {
        let dir = std::env::temp_dir().join(format!("shoji-runs-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, what: &[u8], mode: u32| {
            let path = dir.join(name);
            fs::write(&path, what).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        assert!(runs(&file("a", b"\x7fELF....", 0o755)));
        assert!(runs(&file("b.sh", b"#!/bin/sh\n", 0o755)));
        // One that was just downloaded may not be run yet.
        assert!(runs(&file("c.AppImage", b"\x7fELF....", 0o644)));
        assert!(!runs(&file("d", b"\x7fELF....", 0o644)));
        assert!(!runs(&file("e.pdf", b"%PDF-1.7", 0o755)));
        assert!(!runs(&file("f.AppImage", b"<html>", 0o755)));
        assert!(!runs(&dir) && !runs(&dir.join("none")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn there_is_only_one_bar() {
        let of = |a: &str, b: &str| compare(Path::new(a), Path::new(b));
        let me = "/p/target/release/bar";
        assert_eq!(of(me, "/p/target/release/bar (deleted)"), Built::Restart);
        assert_eq!(of("/p/target/debug/bar", me), Built::Nothing);
        assert_eq!(of("/p/target/release/other", me), Built::Run);
    }
}
