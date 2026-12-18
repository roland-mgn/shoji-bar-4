//! The colors of the shell, chosen the way Zen's workspace theme picker does it: dots on a square
//! pad with a grid of fine points, the angle round the middle being the hue and the distance from
//! it how saturated the color is. One to three colors, the second and third following the first
//! in a harmony; light, dark or by the time of day at the top of the pad, adding, taking away and
//! the harmony at its bottom; under it how much color goes into the glass (accent) and how light
//! or dark the ice is (tint).
//!
//! While a dot or a slider is held the shell follows a draft (`theme::draft`); the settings, and
//! with them ShojiWM and the apps, change once it is let go.

use crate::settings::{ThemeMode, settings};
use crate::theme::{ColorDraft, colors, commit_draft, edit_draft, is_dark, shown};
use crate::ui::*;
use anti_webui::core::images::Bitmap;
use anti_webui::prelude::*;
use anti_webui_md3e::ColorScheme;
use anti_webui_md3e::components::{TimePickerStyle, time_picker};
use anti_webui_md3e::icons;
use anti_webui_md3e::motion::fast_spatial;
use std::sync::Arc;

/// The first dot and its white ring, and the others'.
const DOT: f32 = 38.0;
const DOT_RING: f32 = 6.0;
const SMALL_DOT: f32 = 26.0;
const SMALL_RING: f32 = 3.0;
/// The buttons on the pad.
const BUTTON: f32 = 30.0;
/// The grid of points on the pad: their spacing and radius.
const GRID: f32 = 6.0;
const GRID_DOT: f32 = 1.0;
/// Pixels per point of the grid's bitmap, to stay sharp on scaled outputs.
const DENSITY: f32 = 2.0;
/// The slider's track, and the circle that is dragged along it.
const TRACK: f32 = 8.0;
const THUMB: f32 = 20.0;

/// The pad and the sliders under it, for the Style section of the settings.
pub fn color_picker() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(14.0_f32)
        .child(pad())
        .child(
            show(
                || settings().with(|s| s.mode == ThemeMode::Auto),
                schedule,
            )
            .enter(|s| s.opacity(0.0_f32).translate_y(-6.0_f32))
            .exit(|s| s.opacity(0.0_f32).translate_y(-6.0_f32))
            .transition(emphasized(260)),
        )
        .child(slider_row(
            icons::COLORIZE,
            "Accent",
            |d| d.accent,
            |d, v| d.accent = v,
        ))
        .child(slider_row(
            icons::CONTRAST,
            "Tint",
            |d| d.tint,
            |d, v| d.tint = v,
        ))
}

/// Where a pointer event is on its node, in the node's logical pixels. Events come in the window's
/// physical pixels (1.6 per logical pixel on a 1.6x output), so they are scaled by the node's size
/// in each: without it the dot lands away from the pointer and runs ahead of it.
fn logical_point(e: &PointerEvent, size: (f32, f32)) -> (f32, f32) {
    let sx = if e.rect.width > 0 { size.0 / e.rect.width as f32 } else { 1.0 };
    let sy = if e.rect.height > 0 { size.1 / e.rect.height as f32 } else { 1.0 };
    (e.local.x * sx, e.local.y * sy)
}

/// How far from the middle of a pad of `size` the dots go at full saturation.
fn reach(size: (f32, f32)) -> f32 {
    (size.0.min(size.1) / 2.0 - DOT / 2.0).max(1.0)
}

/// Hue and saturation of a point on the pad.
fn hue_sat_at(size: (f32, f32), x: f32, y: f32) -> (f32, f32) {
    let (dx, dy) = (x - size.0 / 2.0, y - size.1 / 2.0);
    let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
    let sat = ((dx * dx + dy * dy).sqrt() / reach(size)).clamp(0.0, 1.0);
    (hue, sat)
}

/// Where a hue and a saturation are on the pad, from its top left.
fn point_of(size: (f32, f32), hue: f32, sat: f32) -> (f32, f32) {
    let (r, a) = (reach(size), hue.to_radians());
    (size.0 / 2.0 + a.cos() * sat * r, size.1 / 2.0 + a.sin() * sat * r)
}

/// The grid of fine points the pad is covered with: white ones in the dark, black in the light.
fn grid_bitmap(size: (f32, f32), dark: bool) -> Option<Arc<Bitmap>> {
    let (w, h) = (
        (size.0 * DENSITY).round() as u32,
        (size.1 * DENSITY).round() as u32,
    );
    if w == 0 || h == 0 {
        return None;
    }
    let (level, alpha) = if dark { (255.0, 0.09) } else { (0.0, 0.12) };
    let pitch = GRID * DENSITY;
    let radius = GRID_DOT * DENSITY;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let fx = (x as f32 + 0.5).rem_euclid(pitch) - pitch / 2.0;
            let fy = (y as f32 + 0.5).rem_euclid(pitch) - pitch / 2.0;
            let cover = (radius - (fx * fx + fy * fy).sqrt() + 0.5).clamp(0.0, 1.0) * alpha;
            let v = (level * cover).round() as u8;
            pixels.extend_from_slice(&[v, v, v, (cover * 255.0).round() as u8]);
        }
    }
    Some(Arc::new(Bitmap::from_premultiplied(w, h, pixels, false)))
}

/// The square pad: its grid, the dots, and the buttons at its top and bottom. Pressing anywhere on
/// it that isn't a button takes the first dot there, and dragging carries it along.
fn pad() -> Div {
    let size = signal((0.0_f32, 0.0_f32));
    let held = signal(false);
    let hovered = signal(false);
    let place = move |e: &PointerEvent| {
        let size = untrack(|| size.get());
        let (x, y) = logical_point(e, size);
        let (hue, sat) = hue_sat_at(size, x, y);
        edit_draft(|d| {
            d.hue = hue;
            d.sat = sat;
        });
    };
    // The grid is made again only when the pad's size or the mode changes.
    let key = memo(move || (size.get(), is_dark()));
    let cache: std::rc::Rc<std::cell::RefCell<Option<(((f32, f32), bool), Option<Arc<Bitmap>>)>>> =
        Default::default();
    let grid = move || {
        let k = key.get();
        let mut c = cache.borrow_mut();
        match &*c {
            Some((had, bitmap)) if *had == k => bitmap.clone(),
            _ => {
                let bitmap = grid_bitmap(k.0, k.1);
                *c = Some((k, bitmap.clone()));
                bitmap
            }
        }
    };
    let mut pad = div()
        .w_full()
        .relative()
        .overflow_hidden()
        .rounded(14.0_f32)
        .access(|a| a.label("Color picker"))
        .on_resized(move |w, h| {
            if untrack(|| size.get()) != (w, h) {
                size.set((w, h));
            }
        })
        .on_hover(move |h| hovered.set(h))
        .on_pointer_down(move |e| {
            held.set(true);
            place(e);
        })
        .on_pointer_move(move |e| {
            if untrack(|| held.get()) {
                place(e);
            }
        })
        .on_pointer_up(move |_| {
            held.set(false);
            commit_draft();
        })
        // Square: as tall as it is wide.
        .dyn_style(move |s| {
            let fill = if is_dark() {
                rgba(0xffffff00).with_alpha(0.05)
            } else {
                rgba(0x00000000).with_alpha(0.04)
            };
            s.h(size.get().0.max(1.0)).bg(fill)
        })
        .child(
            bitmap_view(grid)
                .absolute()
                .inset(0.0)
                .size_full()
                .pointer_events_none(),
        );
    // The harmony's dots under the first one, which is drawn on top.
    for i in [2_u8, 1] {
        pad = pad.child(show(
            move || settings().with(|s| s.color_count > i),
            move || harmony_dot(size, i),
        ));
    }
    pad.child(first_dot(size, held, hovered))
        .child(
            scheme_buttons()
                .absolute()
                .top(10.0)
                .left(0.0)
                .w_full(),
        )
        .child(
            action_buttons()
                .absolute()
                .bottom(10.0)
                .left(0.0)
                .w_full(),
        )
}

/// A dot in a role of the scheme with a white ring, centred on `at`.
fn dot(
    size: f32,
    ring: f32,
    fill: impl Fn(&ColorScheme) -> Color + 'static,
    at: Memo<(f32, f32)>,
    scale: impl Fn() -> f32 + 'static,
) -> Div {
    div()
        .absolute()
        .left(0.0)
        .top(0.0)
        .size(size)
        .rounded(size / 2.0)
        .border(ring)
        .pointer_events_none()
        .shadows(vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 1.0,
            blur: 6.0,
            spread: 0.0,
            color: rgba(0x00000000).with_alpha(0.28),
            inset: false,
        }])
        .dyn_style(move |s| {
            let (x, y) = at.get();
            s.bg(fill(&colors()))
                .border_color(rgb(0xffffff))
                .translate(x - size / 2.0, y - size / 2.0)
                .scale(scale())
        })
}

/// The dot of the first color: a little bigger under the pointer, bigger still while dragged.
fn first_dot(size: Signal<(f32, f32)>, held: Signal<bool>, hovered: Signal<bool>) -> Div {
    let at = memo(move || {
        let s = shown();
        point_of(size.get(), s.hue, s.sat)
    });
    let grow = follow(
        move || {
            if held.get() {
                1.2
            } else if hovered.get() {
                1.05
            } else {
                1.0
            }
        },
        fast_spatial(),
    );
    dot(DOT, DOT_RING, |c| c.primary, at, move || grow.get())
}

/// The dot of the second (`i` = 1) or third (`i` = 2) color, where the harmony puts it.
fn harmony_dot(size: Signal<(f32, f32)>, i: u8) -> Div {
    let at = memo(move || {
        let s = shown();
        let offset = s
            .harmony
            .offsets(s.color_count)
            .get(i as usize - 1)
            .copied()
            .unwrap_or(0.0);
        point_of(size.get(), s.hue + offset, s.sat)
    });
    let fill = move |c: &ColorScheme| if i == 1 { c.secondary } else { c.tertiary };
    dot(SMALL_DOT, SMALL_RING, fill, at, || 1.0)
}

/// A square button of the pad: no border, a soft fill under the pointer, a firmer one while
/// `selected`, faded while `disabled`. It keeps its presses from moving the dot.
fn pad_button(
    symbol: &'static icons::Symbol,
    name: &'static str,
    selected: impl Fn() -> bool + 'static,
    disabled: impl Fn() -> bool + 'static,
    act: impl Fn() + 'static,
) -> Div {
    let hovered = signal(false);
    let disabled = std::rc::Rc::new(disabled);
    let off = disabled.clone();
    div()
        .size(BUTTON)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(8.0_f32)
        .access(move |a| a.label(name))
        .on_hover(move |h| hovered.set(h))
        .on_pointer_down(|e| e.stop_propagation())
        .on_pointer_up(|e| e.stop_propagation())
        .on_click(move |e| {
            e.stop_propagation();
            if !off() {
                act()
            }
        })
        .dyn_style(move |s| {
            let c = colors();
            let fill = if selected() {
                c.on_surface.with_alpha(0.14)
            } else if hovered.get() && !disabled() {
                c.on_surface.with_alpha(0.08)
            } else {
                c.on_surface.with_alpha(0.0)
            };
            s.bg(fill).opacity(if disabled() { 0.35_f32 } else { 1.0_f32 })
        })
        .child(sym(symbol, 18.0, |c| c.on_surface))
}

/// A row of buttons, centred.
fn button_row(buttons: Vec<Div>) -> Div {
    let mut row = div().flex().flex_row().justify_center().gap(2.0_f32);
    for b in buttons {
        row = row.child(b);
    }
    div().flex().flex_row().justify_center().child(row)
}

/// Auto, light and dark, at the top of the pad.
fn scheme_buttons() -> Div {
    let mode = |m: ThemeMode| move || settings().with(|s| s.mode == m);
    let set = |m: ThemeMode| move || settings().update(move |s| s.mode = m);
    button_row(vec![
        pad_button(
            icons::BRIGHTNESS_AUTO,
            "By time of day",
            mode(ThemeMode::Auto),
            || false,
            set(ThemeMode::Auto),
        ),
        pad_button(
            icons::LIGHT_MODE,
            "Light",
            mode(ThemeMode::Light),
            || false,
            set(ThemeMode::Light),
        ),
        pad_button(
            icons::DARK_MODE,
            "Dark",
            mode(ThemeMode::Dark),
            || false,
            set(ThemeMode::Dark),
        ),
    ])
}

/// Adding a color, taking one away and the next harmony, at the bottom of the pad.
fn action_buttons() -> Div {
    let count = || settings().with(|s| s.color_count);
    button_row(vec![
        pad_button(
            icons::ADD,
            "Add a color",
            || false,
            move || count() >= 3,
            || {
                settings().update(|s| {
                    s.color_count = (s.color_count + 1).min(3);
                    s.harmony = s.harmony.fit(s.color_count);
                })
            },
        ),
        pad_button(
            icons::REMOVE,
            "Remove a color",
            || false,
            move || count() <= 1,
            || {
                settings().update(|s| {
                    s.color_count = s.color_count.saturating_sub(1).max(1);
                    s.harmony = s.harmony.fit(s.color_count);
                })
            },
        ),
        pad_button(
            icons::AUTORENEW,
            "Next harmony",
            || false,
            move || count() <= 1,
            || settings().update(|s| s.harmony = s.harmony.next(s.color_count)),
        ),
    ])
}

/// A time as the clock shows it: `07:30`, or `7:30 AM` on a 12-hour clock.
fn clock_text(minutes: u16, twenty_four: bool) -> String {
    let (h, m) = (minutes / 60 % 24, minutes % 60);
    if twenty_four {
        format!("{h:02}:{m:02}")
    } else {
        let period = if h < 12 { "AM" } else { "PM" };
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {period}")
    }
}

/// When light mode starts and ends, shown while Auto is chosen: two times, and the dial of the one
/// tapped under them.
fn schedule() -> Div {
    // Which time the dial is open for: the start (`Some(true)`), the end, or none.
    let editing = signal(None::<bool>);
    let get = |start: bool| {
        move || settings().with(|s| if start { s.light_start } else { s.light_end })
    };
    let time_chip = move |start: bool| {
        let hovered = signal(false);
        let open = move || editing.get() == Some(start);
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(2.0_f32)
            .px(12.0_f32)
            .py(8.0_f32)
            .rounded(14.0_f32)
            .access(move |a| a.label(if start { "Light mode starts" } else { "Light mode ends" }))
            .on_hover(move |h| hovered.set(h))
            .on_click(move |_| {
                editing.update(|e| *e = if *e == Some(start) { None } else { Some(start) })
            })
            .dyn_style(move |s| {
                let c = colors();
                let fill = if open() {
                    c.primary_container
                } else if hovered.get() {
                    c.on_surface.with_alpha(0.10)
                } else {
                    c.on_surface.with_alpha(0.06)
                };
                s.bg(fill).text_color(if open() {
                    c.on_primary_container
                } else {
                    c.on_surface
                })
            })
            .child(
                static_txt(
                    crate::theme::TextStyle::LABEL_MEDIUM,
                    if start { "Start" } else { "End" },
                )
                .opacity(0.75_f32),
            )
            .child(txt(crate::theme::TextStyle::TITLE_MEDIUM, move || {
                let twenty_four = settings().with(|s| s.clock_24h);
                clock_text(get(start)(), twenty_four)
            }))
    };
    let dial = move |start: bool| {
        show(
            move || editing.get() == Some(start),
            move || {
                let style = if untrack(|| settings().with(|s| s.clock_24h)) {
                    TimePickerStyle::new().twenty_four_hours()
                } else {
                    TimePickerStyle::new()
                };
                div().flex().flex_row().justify_center().pt(6.0_f32).child(time_picker(
                    move || {
                        let m = get(start)();
                        ((m / 60) as u32, (m % 60) as u32)
                    },
                    move |(h, m)| {
                        let minutes = (h * 60 + m) as u16;
                        settings().update(move |s| {
                            if start {
                                s.light_start = minutes
                            } else {
                                s.light_end = minutes
                            }
                        })
                    },
                    style,
                ))
            },
        )
        .enter(|s| s.opacity(0.0_f32).scale(0.96_f32))
        .exit(|s| s.opacity(0.0_f32).scale(0.96_f32))
        .transition(emphasized(260))
    };
    div()
        .flex()
        .flex_col()
        .gap(8.0_f32)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(8.0_f32)
                .child(sym(icons::SCHEDULE, 18.0, |c| c.on_surface_variant))
                .child(static_txt(crate::theme::TextStyle::LABEL_LARGE, "Light mode")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(8.0_f32)
                .child(time_chip(true))
                .child(time_chip(false)),
        )
        .child(dial(true))
        .child(dial(false))
}

/// A knob of the glass: its icon, its name, and a flat slider from 0 to 1.
fn slider_row(
    symbol: &'static icons::Symbol,
    name: &'static str,
    get: fn(&ColorDraft) -> f32,
    set: fn(&mut ColorDraft, f32),
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(10.0_f32)
        .child(sym(symbol, 18.0, |c| c.on_surface_variant))
        .child(
            static_txt(crate::theme::TextStyle::LABEL_LARGE, name)
                .w(48.0)
                .flex_none(),
        )
        .child(flat_slider(name, get, set).flex_1())
}

/// A straight track with round ends and a plain circle on it, black in the light and white in the
/// dark, like Zen's. Dragging it follows the draft, and letting go writes it.
fn flat_slider(
    name: &'static str,
    get: fn(&ColorDraft) -> f32,
    set: fn(&mut ColorDraft, f32),
) -> Div {
    let width = signal(0.0_f32);
    let held = signal(false);
    let hovered = signal(false);
    let value = memo(move || get(&ColorDraft::of(&shown())));
    let take = move |e: &PointerEvent| {
        let w = untrack(|| width.get());
        let (x, _) = logical_point(e, (w, THUMB + 4.0));
        let usable = (w - THUMB).max(1.0);
        let v = ((x - THUMB / 2.0) / usable).clamp(0.0, 1.0);
        edit_draft(|d| set(d, v));
    };
    let grow = follow(
        move || if held.get() || hovered.get() { 1.1 } else { 1.0 },
        fast_spatial(),
    );
    div()
        .h(THUMB + 4.0)
        .relative()
        .access(move |a| a.label(name))
        .on_resized(move |w, _| {
            if untrack(|| width.get()) != w {
                width.set(w);
            }
        })
        .on_hover(move |h| hovered.set(h))
        .on_pointer_down(move |e| {
            held.set(true);
            take(e);
        })
        .on_pointer_move(move |e| {
            if untrack(|| held.get()) {
                take(e);
            }
        })
        .on_pointer_up(move |_| {
            held.set(false);
            commit_draft();
        })
        .child(
            div()
                .absolute()
                .left(THUMB / 2.0 - TRACK / 2.0)
                .top((THUMB + 4.0 - TRACK) / 2.0)
                .h(TRACK)
                .rounded(TRACK / 2.0)
                .pointer_events_none()
                .dyn_style(move |s| {
                    s.w((width.get() - THUMB + TRACK).max(0.0))
                        .bg(colors().on_surface.with_alpha(if is_dark() { 0.22 } else { 0.16 }))
                }),
        )
        .child(
            div()
                .absolute()
                .left(0.0)
                .top(2.0)
                .size(THUMB)
                .rounded(THUMB / 2.0)
                .pointer_events_none()
                .shadows(vec![BoxShadow {
                    offset_x: 0.0,
                    offset_y: 1.0,
                    blur: 4.0,
                    spread: 0.0,
                    color: rgba(0x00000000).with_alpha(0.3),
                    inset: false,
                }])
                .dyn_style(move |s| {
                    let x = value.get() * (width.get() - THUMB).max(0.0);
                    s.bg(if is_dark() { rgb(0xffffff) } else { rgb(0x000000) })
                        .translate(x, 0.0)
                        .scale(grow.get())
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Harmony;

    #[test]
    fn a_point_goes_back_to_its_hue_and_saturation() {
        let size = (300.0, 300.0);
        for (hue, sat) in [(0.0, 0.0), (45.0, 0.5), (200.0, 1.0), (359.0, 0.3)] {
            let (x, y) = point_of(size, hue, sat);
            let (h, s) = hue_sat_at(size, x, y);
            assert!((s - sat).abs() < 1e-3, "{sat} → {s}");
            if sat > 0.0 {
                assert!((h - hue).abs() < 1e-2, "{hue} → {h}");
            }
        }
    }

    #[test]
    fn harmonies_fit_the_count() {
        assert!(Harmony::available(1).is_empty());
        assert_eq!(Harmony::Complementary.fit(3), Harmony::Split);
        assert_eq!(Harmony::Complementary.offsets(2), &[180.0]);
        assert_eq!(Harmony::Triadic.offsets(3), &[120.0, 240.0]);
        assert_eq!(Harmony::Triadic.next(3), Harmony::Split);
    }

    #[test]
    fn going_out_from_the_middle_makes_the_colors_more_vivid() {
        // How colorful the main roles are together: one role alone can sit at the edge of what
        // its tone can show (blue's light primary in the dark) while the others still gain.
        let spread = |sat: f32| {
            let c = crate::theme::scheme_for(&[0x2060d0], sat, true);
            [c.primary, c.primary_container, c.secondary_container, c.surface_container]
                .iter()
                .map(|p| p.r.max(p.g).max(p.b) - p.r.min(p.g).min(p.b))
                .sum::<f32>()
        };
        let (grey, tonal, vivid) = (spread(0.0), spread(0.6), spread(1.0));
        assert!(grey < 0.02, "the middle is grey: {grey}");
        assert!(tonal > grey + 0.1 && vivid > tonal + 0.1, "{grey} < {tonal} < {vivid}");
    }

    #[test]
    fn times_read_as_the_clock_shows_them() {
        assert_eq!(clock_text(7 * 60 + 5, true), "07:05");
        assert_eq!(clock_text(0, false), "12:00 AM");
        assert_eq!(clock_text(19 * 60 + 30, false), "7:30 PM");
    }

    #[test]
    fn light_can_run_through_the_night() {
        let mut s = crate::settings::Settings::default();
        assert!(s.light_at(12 * 60) && !s.light_at(22 * 60));
        (s.light_start, s.light_end) = (20 * 60, 6 * 60);
        assert!(s.light_at(23 * 60) && s.light_at(60) && !s.light_at(12 * 60));
    }

    #[test]
    fn the_default_tint_leaves_the_ice_as_it_was() {
        use crate::theme::ice_shift;
        assert_eq!(ice_shift(crate::settings::TINT_DEFAULT), 0.0);
        assert!(ice_shift(0.0) < 0.0);
        assert!(ice_shift(1.0) > 0.0);
    }
}
