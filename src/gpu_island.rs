//! The island of the graphics card: the dragon on it, how hard it works, and for which programs.
//!
//! Only the dragon is in pixels. What is around it is there to be read, not to be used, so nothing of
//! it looks like a slider or a button.

use crate::appinfo::{app_for, app_id_icon};
use crate::brand_icons::{CHIP, CLOSE, NVIDIA};
use crate::gpu;
use crate::gpu_dragon::{self, dragon};
use crate::gpu_graph::{Loads, graph};
use crate::gpu_stats::{self, Numbers, Program, Reading, Slowed};
use crate::live_activities;
use crate::live_activity_panel::{
    action, caption, click, end_of, end_text, line, quiet, row, rows, title,
};
use crate::panels;
use crate::theme::{TextStyle, live_faint, live_fg, live_muted};
use crate::transfers::format_bytes;
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const GREEN: u32 = 0x8fd014;
/// When it holds itself back.
const TOO_MUCH: u32 = 0xffb13d;
/// The programs' parts of the memory, the largest first.
const PARTS: [u32; 4] = [0x8fd014, 0xe0b13a, 0x4fc3a1, 0x8fa8ff];
/// As many as there are parts to tell apart.
const MOST: usize = PARTS.len();
/// The most pieces the memory is shown in.
const PIECES: usize = 16;

pub(crate) fn body() -> Div {
    let seen: Signal<Option<Reading>> = signal(None);
    let loads = Rc::new(RefCell::new(Loads::default()));
    let take = {
        let loads = loads.clone();
        move |r: Reading| {
            let (load, slowed) = r
                .numbers
                .map_or((0.0, false), |n| (n.load, n.slowed.is_some()));
            loads.borrow_mut().hear(load, slowed);
            seen.set(Some(r));
        }
    };
    if live_activities::is_demo() {
        let r = gpu_stats::demo();
        let slowed = r.numbers.is_some_and(|n| n.slowed.is_some());
        let last = r.numbers.map_or(0.0, |n| n.load);
        if last > 0.05 {
            let was = [
                0.12, 0.3, 0.28, 0.62, 0.5, 0.93, 1.0, 0.97, 0.7, 0.45, 0.55, 0.38, 0.15, 0.42,
                0.74,
            ];
            // The newest are like now.
            let of = |i: usize| match i {
                55.. => (last, slowed),
                _ => {
                    let wave = 1.0 - 0.09 * (i % 4) as f32;
                    ((was[i / 4] * wave).min(1.0), slowed && i > 40)
                }
            };
            loads.borrow_mut().fill((0..60).map(of));
        }
        take(r);
    } else {
        gpu_stats::watch(take);
    }

    let numbers = memo(move || seen.with(|s| s.as_ref().and_then(|s| s.numbers)));
    let programs = memo(move || {
        seen.with(|s| s.as_ref().map(|s| s.programs.clone()))
            .unwrap_or_default()
    });
    let keys = memo(move || {
        programs.with(|l| {
            l.iter()
                .take(MOST)
                .map(|p| p.key.clone())
                .collect::<Vec<_>>()
        })
    });
    let nobody = memo(move || seen.with(Option::is_some) && keys.with(Vec::is_empty));

    rows()
        .child(caption(NVIDIA, gpu::name(), || {
            local_time(Every::Second);
            live_activities::gpu_awake_since()
                .map(|s| format_elapsed(s.elapsed()))
                .unwrap_or_default()
        }))
        .child(scene(seen, numbers, loads))
        .child(show(
            move || numbers.with(Option::is_some),
            move || figures(numbers, programs),
        ))
        .child(
            div().w_full().flex().flex_col().child(
                for_each(
                    move || keys.get(),
                    Clone::clone,
                    move |key| program_row(key, programs),
                )
                .enter(|s| s.opacity(0.0_f32))
                .exit(|s| s.opacity(0.0_f32))
                .transition(apple_fluid(200)),
            ),
        )
        .child(show(
            move || nobody.get(),
            || {
                div().px(8.0_f32).pb(8.0_f32).child(quiet(|| {
                    "No program is using it, so it will turn off soon.".into()
                }))
            },
        ))
}

/// The dragon, and how hard it works.
fn scene(
    seen: Signal<Option<Reading>>,
    numbers: Memo<Option<Numbers>>,
    loads: Rc<RefCell<Loads>>,
) -> Div {
    let slowed = memo(move || numbers.with(|n| n.and_then(|n| n.slowed)));
    let pose = gpu_dragon::pose(
        move || numbers.with(|n| n.map_or(0.0, |n| n.load)),
        move || slowed.get().is_some(),
    );
    let says = line()
        .child(
            txt(TextStyle::BODY_MEDIUM, move || match slowed.get() {
                Some(Slowed::Heat) => "Slowed down by heat".into(),
                Some(Slowed::Power) => "At its power limit".into(),
                None if numbers.with(Option::is_some) => "Load".into(),
                None if seen.with(Option::is_some) => "Asleep".into(),
                None => String::new(),
            })
            .flex_1()
            .dyn_style(move |s| {
                s.text_color(if slowed.get().is_some() {
                    rgb(TOO_MUCH)
                } else {
                    live_muted()
                })
            }),
        )
        .child(end_text(move || {
            let load = numbers.with(|n| n.map(|n| format!("{:.0}%", n.load * 100.0)));
            (load.unwrap_or_default(), live_fg())
        }));
    div()
        .w_full()
        .h(gpu_dragon::TALL)
        .px(8.0_f32)
        .flex()
        .flex_row()
        .gap(12.0_f32)
        .child(dragon(pose))
        .child(
            div()
                .flex_1()
                .min_w(0.0)
                .h_full()
                .flex()
                .flex_col()
                .child(says)
                .child(graph(pose, loads, rgb(GREEN), rgb(TOO_MUCH)).flex_1()),
        )
}

/// Its memory, and what it takes.
fn figures(numbers: Memo<Option<Numbers>>, programs: Memo<Vec<Program>>) -> Div {
    let of = move |f: fn(&Numbers) -> String| {
        txt(TextStyle::BODY_SMALL, move || {
            numbers.with(|n| n.as_ref().map(f).unwrap_or_default())
        })
        .flex_none()
    };
    // Their units say what they are.
    let small = move |f: fn(&Numbers) -> String| of(f).dyn_style(|s| s.text_color(live_muted()));
    div()
        .w_full()
        .flex()
        .flex_col()
        .px(8.0_f32)
        .pt(6.0_f32)
        .gap(8.0_f32)
        .child(memory_pieces(numbers, programs))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(14.0_f32)
                .child(
                    of(|n| memory_text(n.used, n.total))
                        .flex_1()
                        .dyn_style(|s| s.text_color(live_fg())),
                )
                .child(small(|n| {
                    n.power.map_or(String::new(), |w| format!("{w:.0} W"))
                }))
                .child(small(|n| {
                    n.heat.map_or(String::new(), |c| format!("{c} °C"))
                }))
                .child(small(|n| n.clock.map_or(String::new(), clock_text))),
        )
}

/// "5.2 of 8 GB"
fn memory_text(used: u64, total: u64) -> String {
    let gb = |b: u64| {
        let s = format!("{:.1}", b as f64 / (1u64 << 30) as f64);
        s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
    };
    format!("{} of {} GB", gb(used), gb(total))
}

fn clock_text(mhz: u32) -> String {
    if mhz < 1000 {
        format!("{mhz} MHz")
    } else {
        format!("{:.2} GHz", mhz as f32 / 1000.0)
    }
}

/// How much of the bar each program's part takes, and what else is used after them.
fn parts(numbers: Option<Numbers>, programs: &[Program]) -> ([f32; MOST], f32) {
    let Some(n) = numbers.filter(|n| n.total > 0) else {
        return ([0.0; MOST], 0.0);
    };
    let of = |b: u64| (b as f32 / n.total as f32).clamp(0.0, 1.0);
    let each = std::array::from_fn(|i| programs.get(i).map_or(0.0, |p| of(p.memory)));
    let known: f32 = each.iter().sum();
    (each, (of(n.used) - known).max(0.0))
}

/// In how many pieces the memory is shown: one for each GB, or for several if there are many.
fn pieces(total: u64) -> usize {
    let gb = (total as f64 / (1u64 << 30) as f64).round().max(1.0) as usize;
    gb.div_ceil(gb.div_ceil(PIECES))
}

/// The part of piece `i` of `n` that lies between `from` and `to` of the whole, both 0 to 1.
fn inside(i: usize, n: usize, from: f32, to: f32) -> (f32, f32) {
    let at = |x: f32| (x * n as f32 - i as f32).clamp(0.0, 1.0);
    (at(from), at(to))
}

/// The memory as the chips it is made of, filled one after the other in the programs' colors.
fn memory_pieces(numbers: Memo<Option<Numbers>>, programs: Memo<Vec<Program>>) -> Div {
    // Where each part ends, the last one being what else is used.
    let ends = memo(move || {
        let (each, rest) = numbers.with(|n| programs.with(|p| parts(*n, p)));
        let mut end = 0.0;
        std::array::from_fn::<f32, { MOST + 1 }, _>(|i| {
            end += each.get(i).copied().unwrap_or(rest);
            end
        })
    });
    let ends: [Animated<f32>; MOST + 1] = std::array::from_fn(|i| {
        follow(move || ends.with(|e| e[i]), Transition::ms(400).ease_out())
    });
    let count = memo(move || numbers.with(|n| n.map_or(0, |n| pieces(n.total))));
    div()
        .w_full()
        .h(5.0_f32)
        .flex()
        .flex_row()
        .gap(3.0_f32)
        .child(for_each(
            move || (0..count.get()).collect::<Vec<_>>(),
            |i| *i,
            move |i: usize| {
                let mut piece = div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .rounded(1.5_f32)
                    .overflow_hidden()
                    .dyn_style(|s| s.bg(live_faint()));
                for k in 0..=MOST {
                    let color = PARTS
                        .get(k)
                        .map_or(Color::WHITE.with_alpha(0.42), |c| rgb(*c));
                    piece =
                        piece.child(div().absolute().top(0.0_f32).h_full().bg(color).dyn_style(
                            move |s| {
                                let start = k.checked_sub(1).map_or(0.0, |k| ends[k].get());
                                let (from, to) =
                                    inside(i, count.get().max(1), start, ends[k].get());
                                s.left(Length::Percent(from * 100.0))
                                    .w(Length::Percent((to - from).max(0.0) * 100.0))
                            },
                        ));
                }
                piece
            },
        ))
}

fn windows_of(program: &Program) -> Vec<Toplevel> {
    let all = toplevels().all();
    all.iter()
        .filter(|t| program.is_app(&t.app_id))
        .cloned()
        .collect()
}

fn program_row(key: String, programs: Memo<Vec<Program>>) -> Div {
    let place = {
        let key = key.clone();
        memo(move || programs.with(|l| l.iter().position(|p| p.key == key)))
    };
    let program = memo(move || {
        place
            .get()
            .and_then(|i| programs.with(|l| l.get(i).cloned()))
            .unwrap_or_default()
    });
    let first = untrack(|| program.get());
    let game = first.steam.as_ref().map(|id| format!("steam_icon_{id}"));
    let app = app_for(&first.key);
    // A game is called what its window is.
    let name = match (&app, first.key.as_str()) {
        (Some(app), _) => app.name.clone(),
        (None, "shoji_wm") => "ShojiWM".into(),
        _ if game.is_some() => untrack(|| windows_of(&first))
            .first()
            .map_or(first.name.clone(), |t| t.title.clone()),
        _ => first.name.clone(),
    };
    let icon = game
        .and_then(|g| app_id_icon(&g, 64))
        .or_else(|| app_id_icon(&first.key, 64));
    let icon = match icon {
        Some(path) => div()
            .size(20.0_f32)
            .flex_none()
            .child(img(path).size_full().object_fit(ObjectFit::Contain)),
        None => div()
            .size(20.0_f32)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .dyn_style(|s| s.text_color(live_muted()))
            .child(CHIP.view(16.0)),
    };
    let hovered = signal(false);
    let leaving = signal(false);
    row(
        hovered,
        click(move || {
            if let Some(t) = untrack(|| windows_of(&program.get())).first() {
                if t.minimized {
                    drop(t.set_minimized(false));
                }
                drop(t.activate());
                panels::close();
            }
        }),
        line()
            // Which part of the memory is its.
            .child(
                div()
                    .size(8.0_f32)
                    .flex_none()
                    .rounded(2.0_f32)
                    .dyn_style(move |s| {
                        let color = place.get().and_then(|i| PARTS.get(i));
                        let has = program.with(|p| p.memory > 0);
                        s.bg(color.filter(|_| has).map_or(live_faint(), |c| rgb(*c)))
                    }),
            )
            .child(icon)
            .child(title(move || name.clone()))
            .child(end_of(
                hovered,
                end_text(move || {
                    if leaving.get() {
                        return ("Quitting".into(), live_muted());
                    }
                    let memory = program.with(|p| p.memory);
                    let says = if memory == 0 {
                        String::new()
                    } else {
                        format_bytes(memory)
                    };
                    (says, live_muted())
                }),
                move || {
                    if leaving.get() || program.with(|p| p.system || p.pids.is_empty()) {
                        return Vec::new();
                    }
                    vec![action(CLOSE, move || {
                        quit_program(&untrack(|| program.get()));
                        leaving.set(true);
                        // It may ask first whether to save.
                        set_timeout(Duration::from_secs(10), move || {
                            leaving.set_if_changed(false)
                        });
                    })]
                },
            )),
    )
}

/// Closes its windows as their own buttons would, or asks it to end if it has none.
fn quit_program(program: &Program) {
    let windows = untrack(|| windows_of(program));
    if windows.is_empty() {
        gpu_stats::end(program);
    }
    for w in windows {
        drop(w.close());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_memory_and_clock_shortly() {
        assert_eq!(memory_text(5325 << 20, 8151 << 20), "5.2 of 8 GB");
        assert_eq!(memory_text(0, 8151 << 20), "0 of 8 GB");
        assert_eq!(clock_text(210), "210 MHz");
        assert_eq!(clock_text(2497), "2.50 GHz");
    }

    #[test]
    fn the_bar_is_as_full_as_the_memory() {
        let r = gpu_stats::demo();
        let (each, rest) = parts(r.numbers, &r.programs);
        let n = r.numbers.unwrap();
        let full = each.iter().sum::<f32>() + rest;
        assert!((full - n.used as f32 / n.total as f32).abs() < 1e-3);
        assert!(each[0] > each[1] && each[2] > 0.0 && each[3] == 0.0 && rest > 0.0);
        assert_eq!(parts(None, &r.programs), ([0.0; MOST], 0.0));
    }

    #[test]
    fn the_memory_has_a_piece_for_each_gb() {
        assert_eq!(pieces(8151 << 20), 8);
        assert_eq!(pieces(16 << 30), 16);
        // Of 2 GB each.
        assert_eq!(pieces(24 << 30), 12);
        assert_eq!(pieces(0), 1);
        // A quarter to a half of 8 are the third and fourth, whole.
        let full: Vec<_> = (0..8).map(|i| inside(i, 8, 0.25, 0.5)).collect();
        assert_eq!(full[1], (1.0, 1.0));
        assert_eq!(full[2], (0.0, 1.0));
        assert_eq!(full[3], (0.0, 1.0));
        assert_eq!(full[4], (0.0, 0.0));
    }
}
