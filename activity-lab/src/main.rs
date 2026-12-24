//! Activity Lab: tries the Live Activities of a running shoji-bar-4, and leaves nothing behind.
//!
//! ```text
//! activity-lab                    the window
//! activity-lab list               what there is
//! activity-lab run <name>...      starts some and waits for them
//! activity-lab run --short <name> the same, without keeping files for two minutes
//! activity-lab stop               ends a lab that runs, and cleans up
//! ```

mod bar;
mod clean;
mod engine;
mod scenario;
mod sources;
mod ui;

use engine::{Lab, Phase};
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        [] => window(),
        ["janitor"] => {
            clean::janitor();
            Ok(())
        }
        ["list"] => {
            for s in scenario::ALL {
                println!("{:<20} {}: {}", s.id, s.name, s.text);
            }
            Ok(())
        }
        ["stop"] => clean::stop(),
        ["picture", out, rest @ ..] => ui::picture(out, rest),
        ["run", rest @ ..] if !rest.is_empty() => run(rest),
        _ => Err("usage: activity-lab [list | run [--short] <name>... | stop]".into()),
    };
    if let Err(e) = result {
        eprintln!("activity-lab: {e}");
        std::process::exit(1);
    }
}

fn window() -> Result<(), String> {
    let _guard = clean::start()?;
    ui::open(Lab::default())
}

fn run(names: &[&str]) -> Result<(), String> {
    let short = names.contains(&"--short");
    let wanted = names
        .iter()
        .filter(|n| !n.starts_with("--"))
        .map(|n| scenario::by_id(n).ok_or_else(|| format!("there is no {n}; try `list`")))
        .collect::<Result<Vec<_>, _>>()?;
    if !bar::is_running() {
        return Err("the bar isn't running".into());
    }
    let settings = bar::settings();
    if let Some(why) = wanted.iter().find_map(|s| scenario::obstacle(s, &settings)) {
        return Err(why);
    }
    let _guard = clean::start()?;
    let lab = Lab::default();
    for s in wanted {
        lab.start(s);
    }
    let mut said: Vec<(u32, String)> = Vec::new();
    let mut failed = false;
    loop {
        let views = lab.views();
        if views.is_empty() {
            break;
        }
        for v in views {
            let line = match &v.phase {
                Phase::Working => v.says.clone(),
                Phase::Keeping => "Over; its files stay for two minutes".into(),
                Phase::CantRun(why) => {
                    failed = true;
                    format!("Can't go on: {why}")
                }
            };
            if short && v.phase != Phase::Working {
                // Long enough to be seen in the bar.
                let lab = lab.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    lab.stop(v.run);
                });
            }
            let old = said.iter_mut().find(|(run, _)| *run == v.run);
            if line.is_empty() || old.as_ref().is_some_and(|(_, l)| *l == line) {
                continue;
            }
            println!("{:<20} {line}", v.scenario.id);
            match old {
                Some((_, l)) => *l = line,
                None => said.push((v.run, line)),
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if failed { Err("not all of it went as planned".into()) } else { Ok(()) }
}
