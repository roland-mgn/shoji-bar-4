//! The cargo builds that go on, as one pill and its island.
//!
//! `cargo_watch` finds and follows them. Here is what stays of them and for how long: one that
//! worked says so for a moment, one that failed waits until someone has seen it or the same
//! project is built again.

use crate::ai_activities::{self, AiProvider};
use crate::brand_icons::{BOLT, CHECK, CLOSE, COPY, FOLDER, LEAF, PLAY, REPLAY, STOP};
use crate::cargo_ship::{self, WARNED, cargo_ship};
use crate::cargo_watch::{self, Build, Memory, Phase, Piece, Stage, Update, What};
use crate::finished;
use crate::live_activity_panel::{
    Button, UNFOLD_AFTER, action, button, buttons, click, end_of, end_text, line, quiet, row, rows,
    title,
};
use crate::panels;
use crate::programs::{self, Built};
use crate::pill_stack::{self, Entry, News, Stack};
use crate::settings::settings;
use crate::theme::{LIVE_FAIL, TextStyle, live_fg, live_muted};
use crate::transfers::{format_bytes, show_in_folder};
use crate::ui::*;
use anti_webui::prelude::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

/// The id of its activity.
pub const ID: &str = "cargo";
/// How long one that worked says so.
/// The crates that show with their times.
const LISTED: usize = 10;

struct Store {
    builds: Signal<Vec<Build>>,
    memory: Signal<Memory>,
    /// Those that leave some cores free, by process.
    calm: Signal<Vec<u32>>,
}

thread_local! {
    static STORE: Cell<Option<&'static Store>> = const { Cell::new(None) };
}

fn store() -> &'static Store {
    STORE.with(|s| {
        if let Some(st) = s.get() {
            return st;
        }
        let (st, _) = create_root(|| {
            &*Box::leak(Box::new(Store {
                builds: signal(Vec::new()),
                memory: signal(Memory::default()),
                calm: signal(Vec::new()),
            }))
        });
        s.set(Some(st));
        st
    })
}

pub fn install() {
    let to = ui_channel(receive);
    cargo_watch::install(move |u| to.send(u));
    create_root(|| {
        effect(|| {
            let on = settings().with(|s| s.live_activities.cargo);
            cargo_watch::set_enabled(on);
            if !on {
                store().builds.set(Vec::new());
            }
        });
    });
    finished::install(
        ID,
        || {
            store().builds.with(|l| {
                l.iter()
                    .filter(|b| b.phase.ended())
                    .filter_map(|b| Some((b.pid.to_string(), b.started + b.took?)))
                    .collect()
            })
        },
        |pid| {
            store()
                .builds
                .update(|l| l.retain(|b| !b.phase.ended() || b.pid.to_string() != pid));
        },
    );
}

/// What the list is after news of builds.
fn merged(old: &[Build], update: &[Build]) -> Vec<Build> {
    // One that ended stays, except if there is news of the same project.
    let mut out: Vec<Build> = old
        .iter()
        .filter(|b| b.phase.ended() || update.iter().any(|u| u.root == b.root))
        .cloned()
        .collect();
    for new in update {
        let at = out.iter().position(|b| b.root == new.root);
        if new.brief {
            // Too short to show, but what failed before works now.
            if let Some(i) = at
                && new.phase == Phase::Done
                && out[i].phase.failed()
            {
                out.remove(i);
            }
            continue;
        }
        if new.phase == Phase::Stopped {
            if let Some(i) = at
                && out[i].pid == new.pid
            {
                out.remove(i);
            }
            continue;
        }
        match at {
            None => out.push(new.clone()),
            Some(i) => {
                let now = &out[i];
                // Two of one project take turns, so the one that waits doesn't show.
                let waits = new.pid != now.pid
                    && !now.phase.ended()
                    && update.iter().any(|u| u.pid == now.pid)
                    && new.pieces.len() <= now.pieces.len();
                if !waits {
                    out[i] = new.clone();
                }
            }
        }
    }
    // One that is not heard of any more ended without a word.
    out.retain(|b| b.phase.ended() || update.iter().any(|u| u.pid == b.pid));
    out
}

fn receive(u: Update) {
    let st = store();
    if !settings().with_untracked(|s| s.live_activities.cargo) {
        return;
    }
    st.memory.set_if_changed(u.memory);
    st.calm
        .update(|c| c.retain(|pid| u.builds.iter().any(|b| b.pid == *pid && !b.phase.ended())));
    let next = st.builds.with_untracked(|old| merged(old, &u.builds));
    st.builds.set_if_changed(next);
}

fn dismiss(pid: u32) {
    store().builds.update(|l| l.retain(|b| b.pid != pid));
}

/// What builds do to the rest of the system.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Strain {
    None,
    /// They keep so many cores busy that other programs are slower.
    Cores,
    /// There is hardly any memory left.
    Memory,
}

fn strain(cores: f32, all: usize, memory: Memory) -> Strain {
    if memory.free < 0.10 || memory.waits >= 5.0 {
        Strain::Memory
    } else if cores >= all as f32 * 0.62 {
        Strain::Cores
    } else {
        Strain::None
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn strain_now() -> Strain {
    let st = store();
    let cores = st
        .builds
        .with(|l| l.iter().filter(|b| !b.phase.ended()).map(|b| b.cores).sum());
    strain(cores, threads(), st.memory.get())
}

fn strained() -> bool {
    strain_now() != Strain::None
}

// The pill.

pub struct Pill {
    pub failed: bool,
    pub front: String,
    pub label: String,
    pub session_key: String,
    pub peek_token: String,
    pub peek_text: Option<String>,
}

pub fn pill() -> Option<Pill> {
    let front = pill_stack::chosen(ID);
    store().builds.with(|l| {
        let first = shown(l, front.as_deref())?;
        let failed = first.phase.failed();
        Some(Pill {
            failed,
            front: card(first),
            label: "Rust build".into(),
            session_key: format!("{}:{}", first.root.display(), first.pid),
            peek_token: format!("cargo:{}:{failed}", first.pid),
            // Only a failure says something by itself.
            peek_text: failed.then(|| format!("{} failed", first.name)),
        })
    })
}

/// The name of a build among the others behind the pill: there is one to a project.
fn card(b: &Build) -> String {
    b.root.display().to_string()
}

/// What is behind the pill.
pub fn stack() -> Stack {
    let entries = store().builds.with(|l| {
        l.iter()
            .map(|b| Entry {
                id: card(b),
                news: match b.phase {
                    Phase::Done => Some(News::Finished),
                    p if p.failed() => Some(News::Failed),
                    _ => None,
                },
            })
            .collect()
    });
    (ID.to_owned(), entries)
}

/// The one a pill is about: `front`, or else what failed, or else what still goes on.
fn shown<'a>(l: &'a [Build], front: Option<&str>) -> Option<&'a Build> {
    l.iter()
        .find(|b| front.is_some_and(|f| card(b) == f))
        .or_else(|| l.iter().find(|b| b.phase.failed()))
        .or_else(|| l.iter().find(|b| !b.phase.ended()))
        .or(l.first())
}

/// What the pill shows: the ship, in the light of the AI that builds, and at the end how long it
/// took. `front` is the build, or `None` for the one in front.
pub fn compact(vertical: bool, front: Option<String>) -> Div {
    let build = memo(move || {
        let front = front.clone().or_else(|| pill_stack::chosen(ID));
        store().builds.with(|l| shown(l, front.as_deref()).cloned())
    });
    let starter = memo(move || build.with(|b| b.as_ref().and_then(|b| b.starter.clone())));
    let took = memo(move || {
        build.with(|b| {
            b.as_ref()
                .filter(|b| b.phase == Phase::Done)
                .and_then(|b| b.took)
        })
    });
    div()
        .size_full()
        .relative()
        .child(dyn_view(move || {
            // Inside of the rim, which stays as it is on all pills.
            let light = div().absolute().inset(1.0);
            let Some(slug) = starter.get() else {
                return light;
            };
            let ai = AiProvider::from_slug(&slug);
            light
                .overflow_hidden()
                .rounded(crate::live_activities::round(vertical) - 1.0)
                .child(crate::aura::pill_glow(std::array::from_fn(|i| {
                    ai.shade(i as f32 / 3.0)
                })))
        }))
        .child(dyn_view(move || {
            let whole = div().absolute().inset(0.0);
            match took.get() {
                Some(took) => whole.child(crate::live_activities::ends(
                    vertical,
                    CHECK
                        .view(14.0)
                        .dyn_style(|s| s.text_color(rgb(cargo_ship::COMPILED))),
                    crate::live_activities::value(vertical, move || {
                        time_text(took.as_secs_f32()).replace(' ', "")
                    }),
                )),
                None => whole.flex().items_center().justify_center().child(cargo_ship(
                    true,
                    move || build.with(|b| b.as_ref().map(cargo_ship::load)),
                    strained,
                )),
            }
        }))
}

// The island.

pub fn body() -> Div {
    let roots = memo(|| {
        store()
            .builds
            .with(|l| l.iter().map(|b| b.root.clone()).collect::<Vec<_>>())
    });
    rows().child(
        for_each(move || roots.get(), Clone::clone, build_rows)
            .enter(|s| s.opacity(0.0_f32))
            .exit(|s| s.opacity(0.0_f32))
            .transition(apple_fluid(200)),
    )
}

/// "~40 s left"
fn left_text(left: Duration) -> String {
    let s = left.as_secs();
    match s {
        0..=2 => "almost done".into(),
        3..=19 => format!("{s} s left"),
        20..=89 => format!("{} s left", (s + 2) / 5 * 5),
        _ => format!("{} min left", (s + 30) / 60),
    }
}

/// How long something took: "0.4 s", "31 s", "1:12".
fn time_text(secs: f32) -> String {
    if secs < 9.95 {
        format!("{secs:.1} s")
    } else if secs < 60.0 {
        format!("{} s", secs as u32)
    } else {
        format_elapsed(Duration::from_secs_f32(secs))
    }
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "12 of 13 crates"
fn crates_text(b: &Build) -> String {
    let (done, all) = (b.finished(), b.expected);
    match b.phase {
        Phase::Preparing => "Getting ready".into(),
        Phase::Done => format!("{} compiled", counted(done, "crate", "crates")),
        // It is the one the island is named after.
        _ if all == 1 => "1 crate".into(),
        _ if done >= all => counted(done, "crate", "crates"),
        _ => format!("{done} of {}", counted(all, "crate", "crates")),
    }
}

/// "Now: shoji-bar-4 31 s, naga 12 s, +3"
fn now_text(b: &Build) -> String {
    match b.phase {
        Phase::Testing => return "The tests are running".into(),
        Phase::Preparing => return String::new(),
        _ => {}
    }
    let mut now: Vec<&Piece> = b.pieces.iter().filter(|p| !p.done).collect();
    now.sort_by(|a, b| b.took.total_cmp(&a.took));
    if let [one] = now[..] {
        let does = match one.stage {
            Stage::Reading => "Compiling",
            Stage::Optimizing => "Optimizing",
            Stage::Joining => "Final optimizing of",
        };
        let does = if b.phase == Phase::Linking {
            "Linking"
        } else {
            does
        };
        return format!("{does} {}, {}", one.name, time_text(one.took));
    }
    let mut parts: Vec<String> = now
        .iter()
        .take(2)
        .map(|p| format!("{} {}", p.name, time_text(p.took)))
        .collect();
    if now.len() > 2 {
        parts.push(format!("+{}", now.len() - 2));
    }
    parts.join(", ")
}

/// What it is, in words: "Release build, started by Claude Code".
fn what_text(b: &Build) -> String {
    let what = match b.what {
        What::Build | What::Run => "build",
        What::Install => "installation",
        What::Test => "test build",
        What::Bench => "benchmark build",
    };
    let mut profile = b.profile.clone();
    if let Some(first) = profile.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    match &b.starter {
        Some(slug) => format!(
            "{profile} {what}, started by {}",
            AiProvider::from_slug(slug).display_name()
        ),
        None => format!("{profile} {what}"),
    }
}

/// The crates that took longest, those still going first, and how many are left out.
fn slowest(b: &Build) -> (Vec<Piece>, usize) {
    let mut all: Vec<Piece> = b.compiled().cloned().collect();
    all.sort_by(|a, b| {
        (b.failed, !b.done)
            .cmp(&(a.failed, !a.done))
            .then(b.took.total_cmp(&a.took))
    });
    let more = all.len().saturating_sub(LISTED);
    all.truncate(LISTED);
    (all, more)
}

fn focus(b: &Build) {
    match &b.starter {
        Some(slug) => {
            let root = b.root.to_string_lossy();
            let tasks = ai_activities::tasks_for_provider(slug);
            match tasks.iter().find(|t| t.cwd.as_deref() == Some(&*root)) {
                Some(task) => ai_activities::focus_task(task),
                None => ai_activities::focus_provider(slug),
            }
        }
        None => {
            ai_activities::focus_terminal_at(Some(&b.root.to_string_lossy()), "", Some(b.pid));
        }
    }
    panels::close();
}

fn build_rows(root: PathBuf) -> Div {
    let build = memo(move || {
        store()
            .builds
            .with(|l| l.iter().find(|b| b.root == root).cloned())
    });
    let of = move |f: fn(&Build) -> String| {
        move || build.with(|b| b.as_ref().map(f).unwrap_or_default())
    };
    let phase = memo(move || build.with(|b| b.as_ref().map_or(Phase::Done, |b| b.phase)));
    let calm = memo(move || {
        build.with(|b| {
            b.as_ref()
                .is_some_and(|b| store().calm.with(|c| c.contains(&b.pid)))
        })
    });
    let hovered = signal(false);
    let unfolded = signal(false);
    effect(move || {
        if hovered.get() {
            set_timeout(UNFOLD_AFTER, move || unfolded.set(true));
        } else {
            unfolded.set(false);
        }
    });

    let first = line().child(title(of(|b| b.name.clone()))).child(end_of(
        hovered,
        end_text(move || {
            build.with(|b| {
                let Some(b) = b.as_ref() else {
                    return (String::new(), live_fg());
                };
                match b.phase {
                    Phase::Done => (
                        format!(
                            "Done in {}",
                            time_text(b.took.unwrap_or_default().as_secs_f32())
                        ),
                        rgb(cargo_ship::COMPILED),
                    ),
                    Phase::Failed => ("Failed".into(), rgb(LIVE_FAIL)),
                    Phase::TestsFailed => ("Tests failed".into(), rgb(LIVE_FAIL)),
                    Phase::Testing => ("Testing".into(), live_fg()),
                    _ => (b.left.map(left_text).unwrap_or_default(), live_fg()),
                }
            })
        }),
        move || {
            let Some((pid, ended)) = build.with(|b| b.as_ref().map(|b| (b.pid, b.phase.ended())))
            else {
                return Vec::new();
            };
            if ended {
                return vec![action(CLOSE, move || dismiss(pid))];
            }
            let is_calm = calm.get();
            vec![
                action(if is_calm { BOLT } else { LEAF }, move || {
                    cargo_watch::set_calm(pid, !is_calm);
                    store().calm.update(|c| {
                        c.retain(|p| *p != pid);
                        if !is_calm {
                            c.push(pid);
                        }
                    });
                }),
                action(STOP, move || cargo_watch::stop(pid)),
            ]
        },
    ));

    // The ship stays until it has left.
    let sailed = signal(untrack(|| phase.get()) == Phase::Done);
    effect(move || {
        if phase.get() == Phase::Done {
            set_timeout(Duration::from_millis(2900), move || sailed.set(true));
        } else {
            sailed.set(false);
        }
    });
    let ship = show(
        move || !sailed.get(),
        move || {
            cargo_ship(
                false,
                move || build.with(|b| b.as_ref().map(cargo_ship::load)),
                strained,
            )
        },
    )
    .exit(|s| s.opacity(0.0_f32))
    .transition(apple_fluid(260));

    let warnings = memo(move || build.with(|b| b.as_ref().map_or(0, |b| b.warnings as usize)));
    let counts = line()
        .child(quiet(of(crates_text)).flex_none())
        .child(
            txt(TextStyle::BODY_SMALL, move || match warnings.get() {
                0 => String::new(),
                n => counted(n, "warning", "warnings"),
            })
            .flex_1()
            .min_w(0.0)
            .overflow_hidden()
            .dyn_style(|s| s.text_color(rgb(WARNED))),
        )
        .child(
            quiet(move || {
                if phase.get().ended() {
                    return String::new();
                }
                match (strain_now(), calm.get()) {
                    (Strain::Memory, _) => "Memory nearly full".into(),
                    (_, true) => "Apps go first".into(),
                    (Strain::Cores, _) => "Slows apps down".into(),
                    _ => String::new(),
                }
            })
            .flex_none(),
        );
    let now = memo(move || {
        build.with(|b| {
            b.as_ref()
                .filter(|b| !b.phase.ended())
                .map(now_text)
                .unwrap_or_default()
        })
    });
    let now = show(
        move || now.with(|n| !n.is_empty()),
        move || quiet(move || now.get()),
    );
    let more = show(move || unfolded.get(), move || details(build))
        .enter(|s| s.opacity(0.0_f32))
        .exit(|s| s.opacity(0.0_f32))
        .transition(apple_fluid(200));

    let failed = memo(move || phase.get().failed());
    div()
        .w_full()
        .flex()
        .flex_col()
        .child(row(
            hovered,
            click(move || {
                if let Some(b) = untrack(|| build.get()) {
                    focus(&b);
                }
            }),
            div()
                .flex()
                .flex_col()
                .gap(3.0_f32)
                .child(first)
                .child(ship)
                .child(counts)
                .child(now)
                .child(more),
        ))
        .child(show(move || failed.get(), move || error_row(build)))
        .child(buttons(move || {
            build.with(|b| {
                b.as_ref()
                    .filter(|b| b.phase == Phase::Done)
                    .map(finish_buttons)
                    .unwrap_or_default()
            })
        }))
}

/// What can be done with what was built.
fn finish_buttons(b: &Build) -> Vec<Button> {
    const MOST: usize = 2;
    let several = b.outputs.len() > 1;
    let mut out: Vec<Button> = b
        .outputs
        .iter()
        .filter_map(|program| {
            let name = program.file_name()?.to_string_lossy().into_owned();
            let (program, root) = (program.clone(), b.root.clone());
            match programs::built(&program) {
                Built::Nothing => None,
                // ShojiWM starts it again as soon as it is gone.
                Built::Restart => Some(button(REPLAY, "Restart the bar".into(), quit)),
                Built::Run => {
                    let says = if several {
                        format!("Run {name}")
                    } else {
                        "Run".into()
                    };
                    let file = program.clone();
                    let run = button(PLAY, says, move || {
                        programs::run_in_terminal(&program, &root);
                        panels::close();
                    });
                    Some(run.of_file(file))
                }
            }
        })
        .take(MOST)
        .collect();
    let show = b.outputs.first().or(b.folder.as_ref()).cloned();
    if let Some(path) = show {
        out.push(button(FOLDER, "Show in folder".into(), move || {
            show_in_folder(&path.to_string_lossy());
            panels::close();
        }));
    }
    out
}

/// What goes wrong. A click copies all of it.
fn error_row(build: Memo<Option<Build>>) -> Div {
    let errors =
        memo(move || build.with(|b| b.as_ref().map(|b| b.errors.clone()).unwrap_or_default()));
    let copied = signal(false);
    let hovered = signal(false);
    let content = div()
        .flex()
        .flex_col()
        .gap(2.0_f32)
        .child(
            line()
                .child(
                    quiet(move || {
                        errors.with(|e| match e.first().and_then(|e| e.place.clone()) {
                            Some(place) if e.len() > 1 => format!("{place}, +{} more", e.len() - 1),
                            Some(place) => place,
                            None => String::new(),
                        })
                    })
                    .flex_1()
                    .min_w(0.0),
                )
                .child(end_of(
                    hovered,
                    end_text(move || {
                        let says = if copied.get() { "Copied" } else { "" };
                        (says.into(), live_fg())
                    }),
                    move || {
                        if copied.get() || errors.with(Vec::is_empty) {
                            Vec::new()
                        } else {
                            vec![action(COPY, move || copy(errors, copied))]
                        }
                    },
                )),
        )
        .child(
            TextStyle::BODY_SMALL
                .apply(div().w_full().min_w(0.0).child(text(move || {
                    errors.with(|e| match e.first() {
                        Some(e) => e.message.clone(),
                        None if build.with(|b| {
                            b.as_ref().is_some_and(|b| b.phase == Phase::TestsFailed)
                        }) =>
                        {
                            "Not all tests pass. Click to see where they ran.".into()
                        }
                        None => "Cargo stopped with an error. Click to see where it ran.".into(),
                    })
                })))
                .dyn_style(|s| s.text_color(rgb(LIVE_FAIL))),
        );
    row(
        hovered,
        click(move || {
            if untrack(|| errors.with(Vec::is_empty)) {
                if let Some(b) = untrack(|| build.get()) {
                    focus(&b);
                }
            } else {
                copy(errors, copied);
            }
        }),
        content,
    )
}

fn copy(errors: Memo<Vec<cargo_watch::Problem>>, copied: Signal<bool>) {
    let all = untrack(|| {
        errors.with(|e| {
            let all: Vec<_> = e.iter().map(|e| e.text.as_str()).collect();
            all.join("\n\n")
        })
    });
    set_clipboard(ClipboardKind::Clipboard, all);
    copied.set(true);
    set_timeout(Duration::from_millis(1800), move || copied.set(false));
}

/// All there is to know, under the pointer.
fn details(build: Memo<Option<Build>>) -> Div {
    let list = memo(move || build.with(|b| b.as_ref().map(slowest).unwrap_or_default()));
    let of = move |f: fn(&Build) -> String| {
        move || build.with(|b| b.as_ref().map(f).unwrap_or_default())
    };
    let crates = for_each(
        move || (0..list.with(|l| l.0.len())).collect::<Vec<_>>(),
        |i| *i,
        move |i| {
            let piece = memo(move || list.with(|l| l.0.get(i).cloned()));
            let color = move || {
                piece.with(|p| match p {
                    Some(p) if p.failed => rgb(LIVE_FAIL),
                    Some(p) if p.warnings > 0 => rgb(WARNED),
                    Some(p) if !p.done => live_fg(),
                    _ => live_muted(),
                })
            };
            line()
                .child(
                    txt(TextStyle::BODY_SMALL, move || {
                        piece.with(|p| p.as_ref().map(|p| p.name.clone()).unwrap_or_default())
                    })
                    .flex_1()
                    .min_w(0.0)
                    .overflow_hidden()
                    .dyn_style(move |s| s.text_color(color())),
                )
                .child(
                    txt(TextStyle::BODY_SMALL, move || {
                        piece.with(|p| p.as_ref().map(|p| time_text(p.took)).unwrap_or_default())
                    })
                    .flex_none()
                    .dyn_style(move |s| s.text_color(color())),
                )
        },
    );
    let some = |f: Memo<String>| {
        show(
            move || f.with(|t| !t.is_empty()),
            move || quiet(move || f.get()),
        )
    };
    let rest = memo(move || match list.with(|l| l.1) {
        0 => String::new(),
        n => format!("and {n} quicker ones"),
    });
    let reused = memo(of(|b| match b.reused {
        0 => String::new(),
        n => format!("{} ready from before", counted(n, "crate", "crates")),
    }));
    let uses = memo(of(|b| {
        if b.phase.ended() {
            return String::new();
        }
        format!(
            "{:.0} of {} processor threads, {} of memory",
            b.cores.round(),
            threads(),
            format_bytes(b.memory)
        )
    }));
    let usual = memo(of(|b| {
        b.usual
            .map(|u| format!("Usually takes {}", time_text(u.as_secs_f32())))
            .unwrap_or_default()
    }));
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(3.0_f32)
        .pt(5.0_f32)
        .child(quiet(of(what_text)))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(3.0_f32)
                .py(4.0_f32)
                .child(crates),
        )
        .child(some(rest))
        .child(some(reused))
        .child(some(uses))
        .child(some(usual))
}

/// Something to look at in the preview.
pub(crate) fn install_preview_demo() {
    let st = store();
    let phase = match std::env::var("DEMO_BUILD").as_deref() {
        Ok("failed") => Phase::Failed,
        Ok("done") => Phase::Done,
        _ => Phase::Compiling,
    };
    st.builds
        .set(vec![cargo_watch::demo_build(Phase::Compiling, 7)]);
    // Then something happens, so that it can be seen.
    set_timeout(Duration::from_millis(900), move || {
        let done = if phase == Phase::Done { 13 } else { 12 };
        store()
            .builds
            .set(vec![cargo_watch::demo_build(phase, done)]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cargo_watch::demo_build;

    fn at(pid: u32, root: &str, phase: Phase) -> Build {
        Build {
            pid,
            root: root.into(),
            ..demo_build(phase, 3)
        }
    }

    fn pids(l: &[Build]) -> Vec<(u32, Phase)> {
        l.iter().map(|b| (b.pid, b.phase)).collect()
    }

    #[test]
    fn a_failure_waits_for_the_next_build_of_its_project() {
        let failed = merged(
            &[at(1, "/a", Phase::Compiling)],
            &[at(1, "/a", Phase::Failed)],
        );
        assert_eq!(pids(&failed), [(1, Phase::Failed)]);
        let other = merged(&failed, &[at(2, "/b", Phase::Compiling)]);
        assert_eq!(pids(&other), [(1, Phase::Failed), (2, Phase::Compiling)]);
        let again = merged(&other, &[at(3, "/a", Phase::Compiling)]);
        assert_eq!(pids(&again), [(3, Phase::Compiling)]);
        // It works again and was too quick to show.
        let quick = Build {
            brief: true,
            ..at(4, "/a", Phase::Done)
        };
        assert_eq!(merged(&failed, &[quick]), []);
        assert_eq!(pids(&merged(&failed, &[])), [(1, Phase::Failed)]);
    }

    #[test]
    fn what_is_stopped_or_gone_leaves() {
        let on = [at(1, "/a", Phase::Compiling)];
        assert_eq!(merged(&on, &[at(1, "/a", Phase::Stopped)]), []);
        assert_eq!(merged(&on, &[]), []);
    }

    #[test]
    fn a_build_that_waits_for_another_does_not_show() {
        let on = [at(1, "/a", Phase::Compiling)];
        let mut waits = at(2, "/a", Phase::Preparing);
        waits.pieces.clear();
        let now = merged(&on, &[at(1, "/a", Phase::Compiling), waits.clone()]);
        assert_eq!(pids(&now), [(1, Phase::Compiling)]);
        // Then it is its turn.
        let now = merged(&now, &[at(1, "/a", Phase::Done), waits]);
        assert_eq!(pids(&now), [(2, Phase::Preparing)]);
    }

    #[test]
    fn says_it_in_words() {
        assert_eq!(left_text(Duration::from_secs(1)), "almost done");
        assert_eq!(left_text(Duration::from_secs(12)), "12 s left");
        assert_eq!(left_text(Duration::from_secs(43)), "45 s left");
        assert_eq!(left_text(Duration::from_secs(130)), "2 min left");
        assert_eq!(time_text(0.42), "0.4 s");
        assert_eq!(time_text(31.4), "31 s");
        assert_eq!(time_text(72.0), "1:12");
        let b = demo_build(Phase::Compiling, 12);
        assert_eq!(crates_text(&b), "12 of 13 crates");
        assert_eq!(now_text(&b), "Final optimizing of shoji-bar-4, 31 s");
        assert_eq!(what_text(&b), "Release build, started by Claude Code");
        let b = demo_build(Phase::Compiling, 7);
        assert_eq!(now_text(&b), "naga 12 s, wgpu 8.0 s, +2");
    }

    #[test]
    fn lists_the_slowest_and_what_goes_on_first() {
        let (list, more) = slowest(&demo_build(Phase::Compiling, 12));
        assert_eq!((list.len(), more), (LISTED, 3));
        assert_eq!(list[0].name, "shoji-bar-4");
        assert!(list[1].took >= list[2].took);
    }

    #[test]
    fn knows_when_the_system_struggles() {
        let of = |cores, free, waits| strain(cores, 16, Memory { free, waits });
        assert_eq!(of(5.0, 0.5, 0.0), Strain::None);
        assert_eq!(of(11.8, 0.5, 0.0), Strain::Cores);
        assert_eq!(of(2.0, 0.05, 0.0), Strain::Memory);
        assert_eq!(of(2.0, 0.5, 9.0), Strain::Memory);
    }
}
