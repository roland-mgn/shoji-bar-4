//! The window: the pills to choose from, what can be tried with each, and a fuse for each test that
//! burns down to the moment nothing of it is left.

use crate::bar;
use crate::engine::{Lab, Phase, View as Run};
use crate::scenario::{self, Kind, Scenario};
use anti_webui::prelude::*;
use anti_webui_md3e::components::{ButtonSize, ButtonStyle, Ink, styled_button};
use anti_webui_md3e::typography::TextStyle;
use anti_webui_md3e::{ColorScheme, SchemeOptions, SchemeVariant, color_scheme, set_color_scheme};
use std::time::{Duration, Instant};

const SIZE: (i32, i32) = (800, 600);
const PILL: (f32, f32) = (60.0, 30.0);

// As in the bar's `theme.rs`.
const BLUE: u32 = 0x8ecbff;
const FAIL: u32 = 0xff8590;
const PILL_BG: u32 = 0x0d1017;

fn glyph_of(k: Kind) -> &'static str {
    macro_rules! brand {
        ($f:literal) => {
            include_str!(concat!("../../assets/brands/", $f))
        };
    }
    match k {
        Kind::Cargo => r#"<svg viewBox="0 0 24 24"><path d="M12 2.2L20.6 7V17L12 21.8 3.4 17V7ZM12 4.6L6.8 7.5 12 10.4 17.2 7.5ZM5.5 9.2V15.8L11 18.9V12.3ZM18.5 9.2L13 12.3V18.9L18.5 15.8Z"/></svg>"#,
        Kind::Transfers => r#"<svg viewBox="0 0 24 24"><path d="M12 3.4A1.2 1.2 0 0 1 13.2 4.6V13.6L16.5 10.4A1.2 1.2 0 0 1 18.2 12.1L12.85 17.3A1.2 1.2 0 0 1 11.15 17.3L5.8 12.1A1.2 1.2 0 0 1 7.5 10.4L10.8 13.6V4.6A1.2 1.2 0 0 1 12 3.4ZM6 19.2H18A1.1 1.1 0 0 1 18 21.4H6A1.1 1.1 0 0 1 6 19.2Z"/></svg>"#,
        Kind::Ai => brand!("claude-code.svg"),
        Kind::Player => r#"<svg viewBox="0 0 24 24"><path d="M19.5 3.9V15.6A3.3 3.3 0 1 1 17.4 12.5V7.6L9.6 9.3V17.9A3.3 3.3 0 1 1 7.5 14.8V6.4C7.5 5.7 8 5.1 8.7 5L18 2.9C18.8 2.7 19.5 3.2 19.5 3.9Z"/></svg>"#,
        Kind::Capture => MIC,
        Kind::Gpu => brand!("nvidia.svg"),
        Kind::Scripted => r#"<svg viewBox="0 0 24 24"><path d="M13.6 2.4L5 13.2C4.5 13.9 5 14.8 5.8 14.8H10.6L9.4 21.4C9.2 22.4 10.4 23 11 22.2L19.6 11.2C20.1 10.5 19.6 9.6 18.8 9.6H14L15.2 3.2C15.4 2.2 14.2 1.6 13.6 2.4Z"/></svg>"#,
        Kind::Together => r#"<svg viewBox="0 0 24 24"><path d="M7 3.5H17A2.5 2.5 0 0 1 17 8.5H7A2.5 2.5 0 0 1 7 3.5ZM7 9.5H17A2.5 2.5 0 0 1 17 14.5H7A2.5 2.5 0 0 1 7 9.5ZM7 15.5H17A2.5 2.5 0 0 1 17 20.5H7A2.5 2.5 0 0 1 7 15.5Z"/></svg>"#,
    }
}

const MIC: &str = r#"<svg viewBox="0 0 24 24"><path d="M12 2.5A3.6 3.6 0 0 1 15.6 6.1V11.4A3.6 3.6 0 0 1 8.4 11.4V6.1A3.6 3.6 0 0 1 12 2.5ZM5.9 10.4A1 1 0 0 1 6.9 11.4A5.1 5.1 0 0 0 17.1 11.4A1 1 0 0 1 19.1 11.4A7.1 7.1 0 0 1 13 18.4V20.5A1 1 0 0 1 11 20.5V18.4A7.1 7.1 0 0 1 4.9 11.4A1 1 0 0 1 5.9 10.4Z"/></svg>"#;
const CAMERA: &str = r#"<svg viewBox="0 0 24 24"><path d="M4.8 6H13.2A2.6 2.6 0 0 1 15.8 8.6V15.4A2.6 2.6 0 0 1 13.2 18H4.8A2.6 2.6 0 0 1 2.2 15.4V8.6A2.6 2.6 0 0 1 4.8 6ZM17.2 10.6L20.3 8.2C21 7.7 22 8.2 22 9.1V14.9C22 15.8 21 16.3 20.3 15.8L17.2 13.4Z"/></svg>"#;

fn accent(k: Kind) -> Color {
    rgb(match k {
        Kind::Cargo => 0xff9d5c,
        Kind::Transfers => BLUE,
        Kind::Ai => 0xf0845c,
        Kind::Player => 0xf58fc0,
        Kind::Capture => 0xffc069,
        Kind::Gpu => 0x8fd63f,
        Kind::Scripted => 0xb69cff,
        Kind::Together => 0xffffff,
    })
}

fn between(s: &'static str, from: &str, to: &str) -> Option<&'static str> {
    let rest = &s[s.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

/// A shape of one color, as the bar draws them.
fn glyph(file: &'static str, size: f32) -> Div {
    let mut b = [0.0, 0.0, 24.0, 24.0];
    for (slot, v) in b
        .iter_mut()
        .zip(between(file, "viewBox=\"", "\"").unwrap_or("").split(' '))
    {
        *slot = v.parse().unwrap_or(*slot);
    }
    div().size(size).flex_none().child(
        svg().w(size).h(size).view_box(b[0], b[1], b[2], b[3]).child(
            svg::path(between(file, "<path d=\"", "\"").unwrap_or(""))
                .fill_current()
                .fill_rule(FillRule::EvenOdd),
        ),
    )
}

fn txt(style: TextStyle, f: impl Fn() -> String + 'static) -> Div {
    style.apply(div().child(text(f)))
}

fn words(style: TextStyle, s: impl Into<String>) -> Div {
    style.apply(div().child(s.into()))
}

fn quiet(d: Div) -> Div {
    d.dyn_style(|s| s.text_color(color_scheme().on_surface_variant))
}

fn every(period: Duration) -> Signal<u32> {
    fn next(count: Signal<u32>, period: Duration) {
        set_timeout(period, move || {
            if count.is_alive() {
                count.update(|n| *n = n.wrapping_add(1));
                next(count, period);
            }
        });
    }
    let count = signal(0);
    next(count, period);
    count
}

/// The color the bar is set to, for this to look like a part of it.
fn dress(settings: &serde_json::Value) {
    let seed = settings["seed"]
        .as_str()
        .and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok())
        .unwrap_or(0x6750a4);
    set_color_scheme(ColorScheme::from_seed_with(
        rgb(seed),
        SchemeOptions {
            variant: SchemeVariant::TonalSpot,
            dark: true,
            ..Default::default()
        },
    ));
}

#[derive(Clone, Copy)]
struct Shown {
    runs: Signal<Vec<Run>>,
    kind: Signal<Kind>,
    running: Signal<bool>,
    settings: Signal<serde_json::Value>,
}

pub fn open(lab: Lab) -> Result<(), String> {
    App::new()
        .title("Activity Lab")
        .app_id("activity-lab")
        .size(SIZE.0, SIZE.1)
        .run(move || {
            let shown = Shown {
                runs: signal(Vec::new()),
                kind: signal(Kind::Cargo),
                running: signal(bar::is_running()),
                settings: signal(bar::settings()),
            };
            follow_all(&lab, shown);
            view(lab, shown)
        })
        .map_err(|e| e.to_string())
}

/// Keeps what is shown up to date.
fn follow_all(lab: &Lab, shown: Shown) {
    let often = every(Duration::from_millis(200));
    effect({
        let lab = lab.clone();
        move || {
            often.get();
            let now = lab.views();
            if shown.runs.with_untracked(|r| *r != now) {
                shown.runs.set(now);
            }
        }
    });
    let rarely = every(Duration::from_secs(2));
    effect(move || {
        rarely.get();
        let (running, settings) = (bar::is_running(), bar::settings());
        if shown.running.get_untracked() != running {
            shown.running.set(running);
        }
        if shown.settings.with_untracked(|s| *s != settings) {
            shown.settings.set(settings);
        }
    });
}

fn view(lab: Lab, shown: Shown) -> Div {
    dress(&shown.settings.get_untracked());
    let pills = Kind::ALL.into_iter().fold(
        div().flex().flex_col().flex_none().w(196.0).p(12.0_f32).gap(2.0_f32),
        |col, k| col.child(kind_row(k, shown)),
    );
    let tests = {
        let lab = lab.clone();
        div()
            .flex_1()
            .min_w(0.0)
            .h_full()
            .child(dyn_view(move || {
                if shown.running.get() {
                    list(shown.kind.get(), lab.clone(), shown)
                } else {
                    no_bar()
                }
            }))
    };
    page()
        .flex()
        .flex_col()
        .size_full()
        .dyn_style(|s| s.bg(color_scheme().surface).text_color(color_scheme().on_surface))
        .child(title_bar("Activity Lab"))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(0.0)
                .child(pills)
                .child(tests),
        )
        .child(fuses(lab, shown))
}

fn no_bar() -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .h_full()
        .gap(6.0_f32)
        .p(32.0_f32)
        .child(words(TextStyle::TITLE_LARGE, "The bar isn't running"))
        .child(quiet(words(
            TextStyle::BODY_MEDIUM,
            "There is nothing to show pills in. This page comes back when shoji-bar-4 does.",
        )))
}

/// A kind of pill as it is in the bar, and what it is called.
fn kind_row(k: Kind, shown: Shown) -> Div {
    let chosen = memo(move || shown.kind.get() == k);
    let lit = memo(move || {
        shown.runs.with(|r| {
            r.iter()
                .any(|r| r.scenario.kind == k && r.phase == Phase::Working)
        })
    });
    let light = follow(
        move || if lit.get() { 1.0f32 } else { 0.0 },
        Transition::ms(260).ease_out(),
    );
    let ink = Ink::new(|c: &ColorScheme| c.on_surface, || false);
    ink.paint(ink.listen(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(12.0_f32)
            .p(7.0_f32)
            .rounded(22.0_f32)
            .cursor(CursorIcon::Pointer)
            .focusable()
            .child(pill(k, light))
            .child(words(TextStyle::LABEL_LARGE, k.name()))
            .on_click(move |_| shown.kind.set(k))
            .dyn_style(move |s| {
                let c = color_scheme();
                if chosen.get() {
                    s.bg(c.surface_container_highest).text_color(c.on_surface)
                } else {
                    s.text_color(c.on_surface_variant)
                }
            }),
    ))
}

/// The pill itself, in its full color while something of its kind goes on.
fn pill(k: Kind, light: Animated<f32>) -> Div {
    let value = |s: &str| {
        TextStyle { size: 12.0, line_height: 16.0, letter_spacing: 0.1, weight: 500 }
            .apply(div().whitespace_nowrap().child(s.to_owned()))
    };
    let last = match k {
        Kind::Cargo => value("6/8"),
        Kind::Transfers => value("42%"),
        Kind::Ai => value("2/5"),
        Kind::Player => [6.0f32, 12.0, 8.0, 4.0].into_iter().fold(
            div().flex().flex_row().items_center().gap(2.0_f32),
            |row, h| {
                row.child(
                    div()
                        .w(2.5)
                        .h(h)
                        .rounded(1.25_f32)
                        .dyn_style(move |s| s.bg(accent(k).with_alpha(0.62 + 0.38 * light.get()))),
                )
            },
        ),
        Kind::Capture => glyph(CAMERA, 15.0),
        Kind::Gpu => value("5m"),
        Kind::Scripted => value("3m"),
        Kind::Together => value("+4"),
    };
    div()
        .w(PILL.0)
        .h(PILL.1)
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(8.0_f32)
        .rounded(PILL.1 / 2.0)
        .bg(rgb(PILL_BG))
        .child(glyph(glyph_of(k), 16.0))
        .child(last)
        .dyn_style(move |s| {
            let t = light.get();
            s.text_color(accent(k).with_alpha(0.62 + 0.38 * t)).shadows(vec![
                BoxShadow {
                    spread: 1.0,
                    color: Color::WHITE.with_alpha(0.12),
                    inset: true,
                    ..Default::default()
                },
                BoxShadow {
                    blur: 14.0,
                    color: accent(k).with_alpha(0.5 * t),
                    ..Default::default()
                },
            ])
        })
}

fn list(k: Kind, lab: Lab, shown: Shown) -> Div {
    let mut col = div()
        .flex()
        .flex_col()
        .h_full()
        .overflow_y_scroll()
        .pl(16.0_f32)
        .pr(24.0_f32)
        .pt(14.0_f32)
        .pb(20.0_f32);
    for s in scenario::ALL.iter().filter(|s| s.kind == k) {
        col = col.child(test_row(s, lab.clone(), shown));
    }
    if let Some(note) = k.note() {
        col = col.child(quiet(words(TextStyle::BODY_SMALL, note)).pt(14.0_f32).max_w(460.0_f32));
    }
    col
}

fn test_row(s: &'static Scenario, lab: Lab, shown: Shown) -> Div {
    let mine = memo(move || {
        shown.runs.with(|r| {
            r.iter()
                .filter(|r| r.scenario == s || r.group == Some(s.id))
                .map(|r| r.run)
                .collect::<Vec<_>>()
        })
    });
    let on = memo(move || mine.with(|m| !m.is_empty()));
    let obstacle = memo(move || shown.settings.with(|v| scenario::obstacle(s, v)));
    let cant = move || obstacle.with(|o| o.is_some());
    let click = move || {
        let runs = untrack(|| mine.get());
        if runs.is_empty() {
            lab.start(s);
        } else {
            runs.into_iter().for_each(|r| lab.stop(r));
        }
    };
    // Not one button that changes its words: what it does is another thing then.
    let button = dyn_view(move || {
        let click = click.clone();
        let (label, style) = if on.get() {
            ("Stop", ButtonStyle::outlined())
        } else {
            ("Start", ButtonStyle::tonal())
        };
        styled_button(label, style.size(ButtonSize::ExtraSmall).disabled_when(cant))
            .w(72.0)
            .on_click(move |_| {
                if untrack(cant) {
                    return;
                }
                click();
            })
    });
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(20.0_f32)
        .py(9.0_f32)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(0.0)
                .child(words(TextStyle::TITLE_SMALL, s.name))
                .child(quiet(txt(TextStyle::COMPACT_BODY, move || {
                    obstacle.get().unwrap_or_else(|| s.text.to_owned())
                }))),
        )
        .child(div().flex_none().child(button))
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// What a fuse says on its right.
fn left_says(r: &Run, now: Instant) -> String {
    let left = r.ends.saturating_duration_since(now);
    match &r.phase {
        Phase::Working => r.says.clone(),
        Phase::Keeping => format!("Deletes its files in {}", clock(left)),
        Phase::CantRun(why) => why.clone(),
    }
}

/// How much of a fuse is still there.
fn unburnt(r: &Run, now: Instant) -> f32 {
    let all = r.ends.saturating_duration_since(r.began).as_secs_f32();
    let left = r.ends.saturating_duration_since(now).as_secs_f32();
    // Never quite out while something is still there.
    (left / all.max(0.1)).clamp(0.01, 1.0)
}

fn fuses(lab: Lab, shown: Shown) -> Div {
    let some = memo(move || shown.runs.with(|r| !r.is_empty()));
    let many = memo(move || shown.runs.with(|r| r.len() > 1));
    let tick = every(Duration::from_millis(100));
    let stop_all = lab.clone();
    div().flex_none().child(dyn_view(move || {
        if !some.get() {
            return div();
        }
        let (lab, stop_all) = (lab.clone(), stop_all.clone());
        div()
            .flex()
            .flex_row()
            .items_end()
            .gap(20.0_f32)
            .pl(24.0_f32)
            .pr(24.0_f32)
            .py(12.0_f32)
            .dyn_style(|s| s.bg(color_scheme().surface_container_low))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(0.0)
                    .max_h(156.0_f32)
                    .overflow_y_scroll()
                    .child(for_each(
                        move || shown.runs.with(|r| r.iter().map(|r| r.run).collect::<Vec<_>>()),
                        |run| *run,
                        move |run| fuse(run, lab.clone(), shown, tick),
                    )),
            )
            .child(dyn_view(move || {
                if !many.get() {
                    return div();
                }
                let lab = stop_all.clone();
                div().flex_none().pb(5.0_f32).child(
                    styled_button("Stop all", ButtonStyle::tonal().size(ButtonSize::ExtraSmall))
                        .on_click(move |_| lab.stop_all()),
                )
            }))
    }))
}

/// A line in the pill's color that burns down from the right.
fn fuse(run: u32, lab: Lab, shown: Shown, tick: Signal<u32>) -> Div {
    let this = memo(move || shown.runs.with(|r| r.iter().find(|r| r.run == run).cloned()));
    let Some(first) = untrack(|| this.get()) else {
        return div();
    };
    let color = move || {
        this.with(|r| match r {
            Some(r) if matches!(r.phase, Phase::CantRun(_)) => rgb(FAIL),
            Some(r) => accent(r.scenario.kind),
            None => rgb(BLUE),
        })
    };
    let says = memo(move || {
        tick.get();
        this.with(|r| r.as_ref().map(|r| left_says(r, Instant::now())))
            .unwrap_or_default()
    });
    let rest = follow(
        move || {
            tick.get();
            this.with(|r| r.as_ref().map_or(0.0, |r| unburnt(r, Instant::now())))
        },
        Transition::ms(180).ease_out(),
    );
    let line = div()
        .relative()
        .h(8.0)
        .w_full()
        .child(
            div()
                .absolute()
                .left(0.0_f32)
                .right(0.0_f32)
                .top(3.5_f32)
                .h(1.0)
                .bg(Color::WHITE.with_alpha(0.14)),
        )
        .child(
            div()
                .absolute()
                .left(0.0_f32)
                .top(2.5_f32)
                .h(3.0)
                .rounded(1.5_f32)
                .dyn_style(move |s| s.w(pct(100.0 * rest.get())).bg(color())),
        )
        .child(
            // Where it burns.
            div()
                .absolute()
                .top(1.0_f32)
                .size(6.0)
                .ml(-3.0_f32)
                .rounded(3.0_f32)
                .bg(Color::WHITE)
                .dyn_style(move |s| {
                    s.left(pct(100.0 * rest.get())).shadows(vec![BoxShadow {
                        blur: 9.0,
                        spread: 2.0,
                        color: color().with_alpha(0.85),
                        ..Default::default()
                    }])
                }),
        );
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(16.0_f32)
        .py(3.0_f32)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(0.0)
                .gap(3.0_f32)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .gap(16.0_f32)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(8.0_f32)
                                .flex_none()
                                .child(
                                    glyph(glyph_of(first.scenario.kind), 13.0)
                                        .dyn_style(move |s| s.text_color(color())),
                                )
                                .child(words(TextStyle::LABEL_MEDIUM, first.scenario.name).whitespace_nowrap()),
                        )
                        .child(quiet(txt(TextStyle::BODY_SMALL, move || says.get())).whitespace_nowrap()),
                )
                .child(line),
        )
        .child(
            styled_button("Stop", ButtonStyle::text().size(ButtonSize::ExtraSmall))
                .on_click(move |_| lab.stop(run)),
        )
}

/// Draws the window to a file, with made-up tests: `picture out.png [cargo|ai|…] [--running]
/// [--no-bar]`. With `--live X,Y` a click there does what it would in the window.
pub fn picture(out: &str, args: &[&str]) -> Result<(), String> {
    let kind = Kind::ALL
        .into_iter()
        .find(|k| args.contains(&format!("{k:?}").to_lowercase().as_str()))
        .unwrap_or(Kind::Cargo);
    let some = args.contains(&"--running");
    let bar = !args.contains(&"--no-bar");
    let click = args
        .iter()
        .position(|a| *a == "--live")
        .and_then(|i| args.get(i + 1)?.split_once(','))
        .and_then(|(x, y)| Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?)));
    let _guard = click.map(|_| crate::clean::start()).transpose()?;
    let scale = 1.5;
    let px = |n: i32| (n as f64 * scale) as u32;
    let made_up = move || {
        let now = Instant::now();
        let run = |run: u32, id: &str, phase: Phase, says: &str, ago: u64, left: u64| Run {
            run,
            scenario: scenario::by_id(id).expect("it is there"),
            group: None,
            phase,
            says: says.into(),
            began: now.checked_sub(Duration::from_secs(ago)).unwrap_or(now),
            ends: now + Duration::from_secs(left),
        };
        vec![
            run(1, "cargo-error", Phase::Keeping, "", 40, 102),
            run(2, "download", Phase::Working, "63% has come", 11, 127),
            run(3, "ai-story", Phase::Working, "Asks a question", 34, 12),
            run(4, "gpu-light", Phase::CantRun("The NVIDIA card doesn't take the work".into()), "", 3, 5),
        ]
    };
    let pixels = anti_webui::app::headless::render_driven_rgba(
        px(SIZE.0),
        px(SIZE.1),
        scale,
        move || {
            let shown = Shown {
                runs: signal(if some { made_up() } else { Vec::new() }),
                kind: signal(kind),
                running: signal(bar),
                settings: signal(crate::bar::settings()),
            };
            let lab = Lab::default();
            if click.is_some() {
                follow_all(&lab, shown);
            }
            view(lab, shown)
        },
        |ui| {
            use anti_webui::core::event::{Modifiers, PointerButton, WindowEvent};
            use anti_webui::core::geometry::PointF;
            let step = |ui: &mut anti_webui::core::Ui, frames: u32| {
                for _ in 0..frames {
                    std::thread::sleep(Duration::from_millis(16));
                    let now = Instant::now();
                    ui.tick(now);
                    ui.animate(now);
                    ui.update();
                    ui.paint(now);
                }
            };
            step(ui, 40);
            let Some((x, y)) = click else { return };
            let position = PointF::new(x * scale as f32, y * scale as f32);
            let modifiers = Modifiers::default();
            ui.handle_event(WindowEvent::PointerMoved { position, modifiers });
            for pressed in [true, false] {
                ui.handle_event(WindowEvent::PointerButton {
                    position,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers,
                    time: 0,
                });
            }
            step(ui, 240);
        },
    )
    .map_err(|e| e.to_string())?;
    anti_webui::app::headless::write_png(out, px(SIZE.0), px(SIZE.1), &pixels).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fuse_burns_down_and_says_when() {
        let began = Instant::now();
        let at = |s| began + Duration::from_secs(s);
        let mut r = Run {
            run: 1,
            scenario: &scenario::ALL[0],
            group: None,
            phase: Phase::Keeping,
            says: "Built".into(),
            began,
            ends: at(200),
        };
        assert_eq!(unburnt(&r, at(0)), 1.0);
        assert_eq!(unburnt(&r, at(100)), 0.5);
        assert_eq!(unburnt(&r, at(300)), 0.01);
        assert_eq!(left_says(&r, at(98)), "Deletes its files in 1:42");
        r.phase = Phase::Working;
        assert_eq!(left_says(&r, at(98)), "Built");
    }
}
