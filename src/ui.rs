//! Small pieces the bar, the dock and the panels share.

use crate::theme::{TextStyle, colors, glass_shadows, pill_bg};
use anti_webui::prelude::*;
use anti_webui_md3e::ColorScheme;
use anti_webui_md3e::components::{Ink, MaterialShape, ShapeStyle, sized_icon, styled_shape};
use anti_webui_md3e::icons::{self, Symbol};
use anti_webui_md3e::motion::fast_spatial;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A color of the scheme, chosen by a function of it.
pub trait Role: Fn(&ColorScheme) -> Color + Copy + 'static {}
impl<F: Fn(&ColorScheme) -> Color + Copy + 'static> Role for F {}

/// Material's emphasized easing, for what moves in or out of view.
pub fn emphasized(ms: u64) -> Transition {
    Transition::ms(ms).cubic_bezier(0.2, 0.0, 0.0, 1.0)
}

/// Slow out of the start and quick at the end, for things that leave.
pub fn emphasized_accelerate(ms: u64) -> Transition {
    Transition::ms(ms).cubic_bezier(0.3, 0.0, 0.8, 0.15)
}

/// An easing that goes a little past the end and comes back, for things that pop in.
pub fn overshoot(ms: u64) -> Transition {
    Transition::ms(ms).cubic_bezier(0.34, 1.45, 0.64, 1.0)
}

/// An icon of a size, in a color of the scheme.
pub fn sym(symbol: &'static Symbol, size: f32, color: impl Role) -> Div {
    sized_icon(symbol, size).dyn_style(move |s| s.text_color(color(&colors())))
}

/// An icon that changes with what `which` says.
pub fn dyn_sym(which: impl Fn() -> &'static Symbol + 'static, size: f32, color: impl Role) -> Div {
    let which = memo(move || SameSymbol(which()));
    div()
        .size(size)
        .flex_none()
        .child(dyn_view(move || sym(which.get().0, size, color)))
}

/// A symbol compared by which one it is.
#[derive(Clone, Copy)]
struct SameSymbol(&'static Symbol);

impl PartialEq for SameSymbol {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

/// Text in a style of the type scale, which follows what `f` says.
pub fn txt(style: TextStyle, f: impl Fn() -> String + 'static) -> Div {
    style.apply(div().whitespace_nowrap().child(text(f)))
}

/// Text that stays as it is.
pub fn static_txt(style: TextStyle, s: impl Into<String>) -> Div {
    style.apply(div().whitespace_nowrap().child(s.into()))
}

/// How long after the one before it each part of a panel starts to come in.
const SETTLE_STEP: u64 = 45;

/// `node` as a part of a panel that comes in `order` steps after the panel does: it falls into
/// place, growing as it fades in, as the apps of the launcher do. The steps count from when it is
/// first laid out: a panel's layer is only laid out once the compositor has said how big it is,
/// and timers set when it is made could be over by then.
pub fn settle_in(order: usize, node: Div) -> Div {
    let go = signal(false);
    let shown = follow(move || if go.get() { 1.0f32 } else { 0.0 }, fast_spatial());
    let started = Cell::new(false);
    node.on_resized(move |_, _| {
        if !started.replace(true) {
            set_timeout(
                Duration::from_millis(order as u64 * SETTLE_STEP),
                move || {
                    if go.is_alive() {
                        go.set(true);
                    }
                },
            );
        }
    })
    .dyn_style(move |s| {
        let t = shown.get();
        s.opacity(t.clamp(0.0, 1.0))
            .scale(0.85 + 0.15 * t)
            .translate_y(-24.0 * (1.0 - t))
    })
}

/// A floating container of the bar: a pill on `surface_container`.
/// How tall an island of the bar is.
pub const ISLAND: f32 = 30.0;

pub fn island() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .h(ISLAND)
        .rounded(ISLAND / 2.0)
        .shadows(glass_shadows(0.18))
        .dyn_style(|s| s.bg(pill_bg(0.34)))
}

/// Shows that `node` is under the pointer or pressed: it brightens a little in its own shape, in
/// `color`, and gives way under a press.
pub fn pressable(node: Div, color: impl Role) -> Div {
    let ink = Ink::new(move |c: &ColorScheme| color(c), || false);
    let pressed = ink.pressed;
    squish(ink.paint(ink.listen(node)), move || pressed.get(), 0.97)
}

/// `node`, shrunk to `to` of its size while it is pressed, springing back after.
pub fn squish(node: Div, pressed: impl Fn() -> bool + 'static, to: f32) -> Div {
    let size = follow(
        move || if pressed() { to } else { 1.0 },
        Spring::from_ratio(520.0, 0.62),
    );
    node.dyn_style(move |s| {
        let k = size.get();
        // Left alone at rest, for what else sizes it.
        if (k - 1.0).abs() > 0.0005 { s.scale(k) } else { s }
    })
}

/// A round button of an icon, `size` across, that brightens under the pointer.
pub fn icon_btn(symbol: &'static Symbol, size: f32, color: impl Role) -> Div {
    pressable(
        div()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .rounded(size / 2.0)
            .child(sym(symbol, (size * 0.55).round(), color)),
        color,
    )
}

/// A glyph on its own that does something: no shape around it, only brighter under the pointer.
/// What is under it does not get the click.
pub fn bare_button(
    glyph: impl Fn() -> crate::brand_icons::Glyph + 'static,
    size: f32,
    enabled: impl Fn() -> bool + Copy + 'static,
    f: impl Fn() + 'static,
) -> Div {
    let hovered = signal(false);
    let pressed = signal(false);
    let glyph = memo(glyph);
    let light = follow(
        move || match (enabled(), hovered.get()) {
            (false, _) => 0.28f32,
            (true, false) => 0.86,
            (true, true) => 1.0,
        },
        Transition::ms(140).ease_out(),
    );
    squish(
        div()
            .size(size + 8.0)
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .cursor(CursorIcon::Pointer)
            .on_hover(move |h| hovered.set(h))
            .on_active(move |a| pressed.set(a))
            .on_click(move |e| {
                e.stop_propagation();
                if untrack(enabled) {
                    f();
                }
            })
            .child(
                div()
                    .dyn_style(move |s| s.opacity(light.get()))
                    .child(dyn_view(move || glyph.get().view(size))),
            ),
        move || pressed.get(),
        0.86,
    )
}

/// Text whose characters roll into place when they change: the old one goes up and out, the new
/// one comes up from below. `width` says how wide each character's cell is.
pub fn rolling_text(
    f: impl Fn() -> String + 'static,
    style: TextStyle,
    width: impl Fn(char) -> f32 + Copy + 'static,
) -> Div {
    let chars = memo(move || f().chars().collect::<Vec<char>>());
    let height = style.line_height;
    div().flex().flex_row().flex_none().child(for_each(
        move || (0..chars.with(|c| c.len())).collect::<Vec<_>>(),
        |i| *i,
        move |i| {
            let ch = memo(move || chars.with(|c| c.get(i).copied().unwrap_or(' ')));
            div()
                .relative()
                .h(height)
                .flex_none()
                .overflow_hidden()
                .transition_of([Prop::Width], emphasized(400))
                .dyn_style(move |s| s.w(width(ch.get())))
                .child(
                    for_each(
                        move || vec![ch.get()],
                        |c| *c,
                        move |c| {
                            style.apply(
                                div()
                                    .absolute()
                                    .inset(0.0)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(c.to_string()),
                            )
                        },
                    )
                    .enter(move |s| s.translate_y(height * 0.9).opacity(0.0_f32))
                    .exit(move |s| s.translate_y(-height * 0.9).opacity(0.0_f32))
                    .transition(emphasized(550)),
                )
        },
    ))
}

/// A number for something a shader draws, for it to find its parameters among those of the others.
pub fn shader_id() -> f32 {
    thread_local! {
        static MADE: Cell<u16> = const { Cell::new(0) };
    }
    MADE.with(|m| m.replace(m.get().wrapping_add(1))) as f32
}

/// Counts up once every `period`, for what says how long something has taken.
pub fn every(period: Duration) -> Signal<u32> {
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

/// Seconds since `running` last became true, going on frame by frame only while it stays so: a
/// [`clock`] that asks for no frames the rest of the time.
pub fn clock_while(running: impl Fn() -> bool + 'static) -> Signal<f32> {
    ticker(running, None)
}

/// [`clock_while`] that goes on only `per_second` times a second, for what moves without having
/// to be smooth: it costs a fraction of the frames.
pub fn clock_at(per_second: u32, running: impl Fn() -> bool + 'static) -> Signal<f32> {
    ticker(
        running,
        Some(Duration::from_secs_f32(1.0 / per_second.max(1) as f32)),
    )
}

thread_local! {
    static TICKING: Cell<usize> = const { Cell::new(0) };
}

/// How many clocks are going on now. Each asks for frames, so one that never stops is what keeps
/// the shell busy: `shoji-bar-4 msg status` tells.
pub fn ticking() -> usize {
    TICKING.with(Cell::get)
}

/// Counted while a clock goes on, however it ends.
struct Ticking;

impl Ticking {
    fn new() -> Self {
        TICKING.with(|t| t.set(t.get() + 1));
        Self
    }
}

impl Drop for Ticking {
    fn drop(&mut self) {
        TICKING.with(|t| t.set(t.get().saturating_sub(1)));
    }
}

fn ticker(running: impl Fn() -> bool + 'static, every: Option<Duration>) -> Signal<f32> {
    struct Run {
        time: Signal<f32>,
        start: Instant,
        running: Memo<bool>,
        every: Option<Duration>,
        /// Which run is the latest: one that went off and on again before its next tick is over.
        latest: Rc<Cell<u64>>,
        me: u64,
        _counted: Ticking,
    }
    fn next(run: Run) {
        let every = run.every;
        let step = move |now: Instant| {
            if run.time.is_alive()
                && run.latest.get() == run.me
                && untrack(|| run.running.get())
            {
                run.time
                    .set(now.saturating_duration_since(run.start).as_secs_f32());
                next(run);
            }
        };
        match every {
            None => request_frame(step),
            Some(every) => drop(set_timeout(every, move || step(Instant::now()))),
        }
    }
    let running = memo(running);
    let time = signal(0.0f32);
    let latest = Rc::new(Cell::new(0u64));
    effect(move || {
        if running.get() {
            let me = latest.get() + 1;
            latest.set(me);
            next(Run {
                time,
                start: Instant::now(),
                running,
                every,
                latest: latest.clone(),
                me,
                _counted: Ticking::new(),
            });
        }
    });
    time
}

/// The mark of the launcher, see [`cookie_glyph`].
pub fn launcher_glyph(
    open: Memo<bool>,
    hovered: Signal<bool>,
    icon_size: impl Fn() -> f32 + 'static,
) -> Div {
    cookie_glyph(icons::APPS, open, hovered, icon_size)
}

/// The mark of what opens something big: a four-sided cookie that blooms into a nine-sided one
/// under the pointer and rounds into a circle with a cross while it is open. It fills its box.
pub fn cookie_glyph(
    symbol: &'static Symbol,
    open: Memo<bool>,
    hovered: Signal<bool>,
    icon_size: impl Fn() -> f32 + 'static,
) -> Div {
    let turn = follow(move || if open.get() { 90.0 } else { 0.0 }, fast_spatial());
    styled_shape(
        move || {
            if open.get() {
                MaterialShape::Circle
            } else if hovered.get() {
                MaterialShape::Cookie9Sided
            } else {
                MaterialShape::Cookie4Sided
            }
        },
        ShapeStyle::new()
            .color(move |c| {
                if open.get() {
                    c.primary
                } else {
                    c.primary_container
                }
            })
            .spring(fast_spatial())
            .rotation(move || {
                if hovered.get() && !open.get() {
                    45.0
                } else {
                    0.0
                }
            }),
    )
    .flex()
    .items_center()
    .justify_center()
    .child(
        div()
            .dyn_style(move |s| {
                let c = colors();
                s.rotate(turn.get()).text_color(if open.get() {
                    c.on_primary
                } else {
                    c.on_primary_container
                })
            })
            .child(dyn_view(move || {
                let size = icon_size();
                sized_icon(
                    if open.get() {
                        icons::CLOSE
                    } else {
                        symbol
                    },
                    size,
                )
            })),
    )
}

/// Formats an elapsed duration cleanly as `MM:SS` or `H:MM:SS`.
pub fn format_elapsed(d: Duration) -> String {
    let total = d.as_secs();
    let hours = total / 3600;
    let mins = (total / 60) % 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Smooth Apple-style deceleration curve with zero bounce for slide-fade transitions.
pub fn apple_fluid(ms: u64) -> Transition {
    Transition::ms(ms).cubic_bezier(0.32, 0.72, 0.0, 1.0)
}

/// A line that shows how far something is and that can be clicked or dragged. It has no handle.
/// Rests as a crisp `4px` rounded line and springs smoothly to `9px` on hover and `10px` on drag.
pub fn apple_scrubber(
    value: impl Fn() -> f32 + Copy + 'static,
    tint: impl Fn() -> Color + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_preview: impl Fn(Option<f32>) + 'static,
    on_commit: impl Fn(f32) + 'static,
) -> Div {
    let on_preview = Rc::new(on_preview);
    let on_commit = Rc::new(on_commit);
    let hovered = signal(false);
    let dragging = signal(false);
    let thickness = follow(
        move || {
            if dragging.get() {
                10.0_f32
            } else if hovered.get() && enabled() {
                9.0_f32
            } else {
                4.0_f32
            }
        },
        Spring::from_ratio(360.0, 0.96),
    );
    let bright = follow(
        move || {
            if dragging.get() {
                1.0_f32
            } else if hovered.get() && enabled() {
                0.85_f32
            } else {
                0.0_f32
            }
        },
        Spring::from_ratio(320.0, 0.98),
    );
    let ratio_of = |local_x: f32, width: i32| (local_x / width.max(1) as f32).clamp(0.0, 1.0);
    let p_drag = on_preview.clone();
    let c_drag = on_commit.clone();

    let track = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .dyn_style(move |s| {
            let h = thickness.get().clamp(3.0, 12.0);
            let b = bright.get().clamp(0.0, 1.0);
            s.h(h)
                .rounded(h / 2.0)
                .bg(rgba(0xffffff00).with_alpha(0.20 + 0.08 * b))
        })
        .child(div().h_full().dyn_style(move |s| {
            let pct = (value().clamp(0.0, 1.0) * 100.0).clamp(0.0, 100.0);
            let b = bright.get().clamp(0.0, 1.0);
            s.w(Length::Percent(pct))
                .bg(tint().with_alpha(0.78 + 0.18 * b))
        }));

    div()
        .relative()
        .w_full()
        .h(24.0_f32)
        .flex()
        .items_center()
        .flex_none()
        .on_hover(move |h| hovered.set(h))
        .on_click(move |e| {
            e.stop_propagation();
            if untrack(enabled) {
                on_commit(ratio_of(e.local.x, e.rect.width));
            }
        })
        .on_grab(move |e| {
            if !untrack(enabled) {
                return;
            }
            let ratio = ratio_of(e.local.x, e.rect.width);
            match e.phase {
                GrabPhase::Start | GrabPhase::Move => {
                    dragging.set(true);
                    p_drag(Some(ratio));
                }
                GrabPhase::End => {
                    dragging.set(false);
                    c_drag(ratio);
                }
                GrabPhase::Cancel => {
                    dragging.set(false);
                    p_drag(None);
                }
            }
        })
        .dyn_style(move |s| {
            if enabled() {
                s.cursor(CursorIcon::Pointer)
            } else {
                s
            }
        })
        .child(track)
}

#[cfg(test)]
mod tests {
    use super::format_elapsed;
    use std::time::Duration;

    #[test]
    fn formats_elapsed_durations_compactly() {
        assert_eq!(format_elapsed(Duration::from_secs(0)), "0:00");
        assert_eq!(format_elapsed(Duration::from_secs(9)), "0:09");
        assert_eq!(format_elapsed(Duration::from_secs(125)), "2:05");
        assert_eq!(format_elapsed(Duration::from_secs(3723)), "1:02:03");
    }
}
