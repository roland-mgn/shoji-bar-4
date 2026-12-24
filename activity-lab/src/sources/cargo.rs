//! Real builds of a project that is written for it and deleted afterwards.

use crate::clean::{command, end};
use crate::engine::Ctx;
use crate::sources::spawn;
use std::fmt::Write;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Child;
use std::time::Duration;

/// Always the same names, so that the times the bar keeps of them don't become more and more.
const PROJECT: &str = "lab-ship";
/// Each crate with what it needs and how many functions it has.
const CRATES: [(&str, &[&str], usize); 7] = [
    ("lab-timber", &[], 30),
    ("lab-rope", &[], 24),
    ("lab-canvas", &[], 26),
    ("lab-hull", &["lab-timber"], 36),
    ("lab-rigging", &["lab-rope", "lab-canvas"], 30),
    ("lab-cannon", &["lab-timber"], 20),
    ("lab-crew", &["lab-hull", "lab-rigging"], 28),
];

#[derive(Clone, Copy, PartialEq)]
enum Flaw {
    None,
    Warnings,
    Error,
    TestFails,
}

/// Functions that give the compiler something to do.
fn functions(crate_name: &str, n: usize) -> String {
    let mut out = String::from("#![allow(clippy::all)]\n");
    let seed = crate_name.len();
    for i in 0..n {
        let k = i * 7 + seed;
        let _ = write!(
            out,
            "pub fn part_{i}(x: u64) -> u64 {{\n    let mut v: Vec<u64> = (0..(x % 61 + {k})).map(|a| a.wrapping_mul({m}) ^ x).collect();\n    v.sort_by_key(|a| a.rotate_left({r}));\n    let s: std::collections::BTreeMap<u64, String> = v.iter().map(|a| (a % 97, format!(\"{{a}}-{i}\"))).collect();\n    s.iter().map(|(k, t)| k + t.len() as u64).fold(x, |a, b| a.wrapping_add(b).rotate_left(3))\n}}\n",
            m = k * 2 + 3,
            r = i % 63 + 1,
        );
    }
    let _ = write!(out, "pub fn all(x: u64) -> u64 {{\n    let mut y = x;\n");
    for i in 0..n {
        let _ = writeln!(out, "    y = part_{i}(y);");
    }
    out.push_str("    y\n}\n");
    out
}

fn ident(name: &str) -> String {
    name.replace('-', "_")
}

fn write_project(dir: &Path, flaw: Flaw) -> std::io::Result<()> {
    let manifest = |name: &str, needs: &[&str], up: &str| {
        let mut out = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n"
        );
        for n in needs {
            let _ = writeln!(out, "{n} = {{ path = \"{up}{n}\" }}");
        }
        out
    };
    for (name, needs, n) in CRATES {
        let src = dir.join("parts").join(name).join("src");
        fs::create_dir_all(&src)?;
        fs::write(src.parent().unwrap().join("Cargo.toml"), manifest(name, needs, "../"))?;
        let mut code = functions(name, n);
        for d in needs {
            let _ = writeln!(code, "pub fn with_{0}(x: u64) -> u64 {{ {0}::all(x) }}", ident(d));
        }
        match flaw {
            Flaw::Warnings if name == "lab-rope" || name == "lab-hull" => code.push_str(
                "pub fn knots() -> u32 {\n    let spare = 3;\n    let mut length = 12;\n    length\n}\nfn never_tied() {}\n",
            ),
            Flaw::Error if name == "lab-rigging" => code.push_str(
                "pub fn sails() -> u32 {\n    let count: u32 = \"three\";\n    count\n}\n",
            ),
            _ => {}
        }
        fs::write(src.join("lib.rs"), code)?;
    }
    let all: Vec<&str> = CRATES.iter().map(|c| c.0).collect();
    let mut root = manifest(PROJECT, &all, "parts/");
    // Little optimizing, and quick to link: enough for the bar to see and no more.
    root.push_str("\n[workspace]\nmembers = [\"parts/*\"]\n\n[profile.dev]\nopt-level = 1\ndebug = false\nincremental = false\n\n[profile.test]\nopt-level = 1\ndebug = false\nincremental = false\n");
    fs::write(dir.join("Cargo.toml"), root)?;
    fs::create_dir_all(dir.join("src"))?;
    let uses: String = all
        .iter()
        .map(|c| format!("    sum = {}::all(sum);\n", ident(c)))
        .collect();
    let last_test = if flaw == Flaw::TestFails {
        "assert_eq!(\"port\", \"starboard\", \"the ship turns the wrong way\");"
    } else {
        "assert_eq!(2 + 2, 4);"
    };
    fs::write(
        dir.join("src/main.rs"),
        format!(
            r#"use std::time::Duration;

fn build() -> u64 {{
    let mut sum = 1;
{uses}    sum
}}

fn main() {{
    println!("The ship from Activity Lab sails (its number is {{}}).", build() % 1000);
    for i in (1..=8).rev() {{
        println!("  back in the harbor in {{i}}");
        std::thread::sleep(Duration::from_secs(1));
    }}
}}

#[cfg(test)]
mod tests {{
    use std::time::Duration;
    fn wait() {{ std::thread::sleep(Duration::from_millis(1500)); }}
    #[test]
    fn a_floats() {{ wait(); assert!(super::build() > 0); }}
    #[test]
    fn b_steers() {{ wait(); }}
    #[test]
    fn c_turns() {{ wait(); {last_test} }}
}}
"#
        ),
    )
}

fn start(ctx: &Ctx, flaw: Flaw, args: &[&str], claude: bool) -> Result<Child, String> {
    // Not deleted while Cargo writes to it: the folder goes after what is put on the list later.
    let dir = ctx.folder("cargo")?.join(PROJECT);
    write_project(&dir, flaw).map_err(|e| format!("Can't write the project: {e}"))?;
    let mut c = command("cargo");
    c.args(args)
        // Little enough to go on working beside it.
        .args(["-j", "2", "--offline"])
        .current_dir(&dir);
    if args[0] == "test" {
        c.args(["--", "--test-threads", "1"]);
    }
    if claude {
        c.env("CLAUDECODE", "1").env("CLAUDE_CODE_ENTRYPOINT", "cli");
    }
    unsafe {
        c.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            Ok(())
        });
    }
    ctx.say("Compiles 8 crates");
    spawn(&mut c)
}

/// Waits for it to end. `good` is how it should.
fn wait(ctx: &Ctx, mut child: Child, good: bool) -> Result<(), String> {
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            ctx.say(if good { "Built" } else { "Failed, as it should" });
            if status.success() != good {
                return Err(format!("cargo ended in another way than planned ({status})"));
            }
            return Ok(());
        }
        if !ctx.sleep(Duration::from_millis(200)) {
            end(&mut child, libc::SIGINT);
            return Ok(());
        }
    }
}

pub fn works(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::None, &["build"], false)?;
    wait(ctx, c, true)
}
pub fn warnings(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::Warnings, &["build"], false)?;
    wait(ctx, c, true)
}
pub fn error(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::Error, &["build"], false)?;
    wait(ctx, c, false)
}
pub fn tests_pass(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::None, &["test"], false)?;
    wait(ctx, c, true)
}
pub fn tests_fail(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::TestFails, &["test"], false)?;
    wait(ctx, c, false)
}
pub fn run(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::None, &["run"], false)?;
    wait(ctx, c, true)
}
pub fn by_claude(ctx: &Ctx) -> Result<(), String> {
    let c = start(ctx, Flaw::None, &["build"], true)?;
    wait(ctx, c, true)
}
pub fn stopped(ctx: &Ctx) -> Result<(), String> {
    let mut c = start(ctx, Flaw::None, &["build"], false)?;
    ctx.secs(6.0);
    if !matches!(c.try_wait(), Ok(None)) {
        return Err("The build was over before it could be stopped".into());
    }
    ctx.say("Stopped, as with Ctrl+C");
    end(&mut c, libc::SIGINT);
    ctx.secs(4.0);
    Ok(())
}
