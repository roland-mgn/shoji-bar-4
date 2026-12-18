//! The settings of the shell, a page of the Control Center behind its gear: who is here and their
//! picture, the colors, the clock, and the scroll bars.

use crate::cc_pages::header;
use crate::control_center::{Page, open_at, section};
use crate::settings::{BarPosition, settings};
use crate::theme::{TextStyle, colors};
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui_md3e::components::{
    ButtonSize, ButtonStyle, connected_button_group, styled_button, switch,
};
use anti_webui_md3e::icons;
use anti_webui_md3e::motion::fast_spatial;

pub fn settings_page() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(12.0_f32)
        .child(header("Settings", div()))
        .child(settle_in(1, account_section()))
        .child(settle_in(2, style_section()))
        .child(settle_in(3, bar_section()))
        .child(settle_in(4, clock_section()))
        .child(settle_in(5, scrolling_section()))
}

/// The heading of a section: an icon and its name.
fn heading(symbol: &'static icons::Symbol, title: &'static str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(8.0_f32)
        .child(sym(symbol, 18.0, |c| c.primary))
        .child(static_txt(TextStyle::TITLE_SMALL, title))
}

/// The user's picture, and the ways to change it.
fn account_section() -> Div {
    let chosen = memo(|| settings().with(|s| s.avatar.is_some()));
    let said = move || {
        if chosen.get() {
            "Your picture"
        } else if crate::user::picture().is_some() {
            "The desktop's picture"
        } else {
            "No picture yet"
        }
        .to_owned()
    };
    section().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(14.0_f32)
            .child(crate::user::avatar(64.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(0.0)
                    .gap(8.0_f32)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(static_txt(TextStyle::TITLE_MEDIUM, crate::user::name()))
                            .child(
                                txt(TextStyle::BODY_SMALL, said)
                                    .dyn_style(|s| s.text_color(colors().on_surface_variant)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(6.0_f32)
                            .child(
                                styled_button(
                                    "Change picture",
                                    ButtonStyle::tonal()
                                        .size(ButtonSize::ExtraSmall)
                                        .icon(icons::ADD_PHOTO_ALTERNATE),
                                )
                                // The chooser is a window, which the panel would cover; the
                                // panel comes back here once it is closed.
                                .on_click(|_| {
                                    crate::panels::close();
                                    crate::user::choose_picture(|| open_at(Page::Settings));
                                }),
                            )
                            .child(
                                show(
                                    move || chosen.get(),
                                    || {
                                        styled_button(
                                            "Remove",
                                            ButtonStyle::text().size(ButtonSize::ExtraSmall),
                                        )
                                        .on_click(|_| crate::user::forget_picture())
                                    },
                                )
                                .enter(|s| s.opacity(0.0_f32).scale(0.8_f32))
                                .exit(|s| s.opacity(0.0_f32).scale(0.8_f32))
                                .transition(overshoot(320)),
                            ),
                    ),
            ),
    )
}

/// Where the bar is shown.
fn bar_section() -> Div {
    let positions = BarPosition::ALL;
    section()
        .child(heading(icons::DESKTOP_WINDOWS, "Bar position"))
        .child(connected_button_group(
            positions.map(|p| p.label()),
            ButtonStyle::tonal(),
            move |i| settings().with(|s| s.bar_position == positions[i]),
            move |i| settings().update(|s| s.bar_position = positions[i]),
        ))
}

/// A setting that is on or off: its name, and its switch.
fn switch_row(label: &'static str, on: Binding<bool>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .px(4.0_f32)
        .child(static_txt(TextStyle::BODY_MEDIUM, label).flex_1())
        .child(switch(on))
}

/// Whether scroll bars are drawn, in the shell and in the GTK and Qt apps (see
/// [`crate::system_scrollbars`]).
fn scrolling_section() -> Div {
    section()
        .child(heading(icons::SWIPE_VERTICAL, "Scrolling"))
        .child(switch_row(
            "Show scroll bars in all apps",
            Binding::new(
                || settings().with(|s| s.show_scrollbars),
                |on| settings().update(|s| s.show_scrollbars = on),
            ),
        ))
}

/// How the clock in the bar reads.
fn clock_section() -> Div {
    let row = switch_row;
    section()
        .child(heading(icons::SCHEDULE, "Clock"))
        .child(row(
            "24-hour time",
            Binding::new(
                || settings().with(|s| s.clock_24h),
                |on| settings().update(|s| s.clock_24h = on),
            ),
        ))
        .child(row(
            "Show seconds",
            Binding::new(
                || settings().with(|s| s.clock_seconds),
                |on| settings().update(|s| s.clock_seconds = on),
            ),
        ))
}

/// The colors: the wallpaper, then the color picker (hues, accent, tint, light or dark).
fn style_section() -> Div {
    section()
        .child(heading(icons::PALETTE, "Style & color"))
        .child(wallpapers())
        .child(crate::color_picker::color_picker())
}

/// The pictures to choose a wallpaper from. The colors stay as the picker has them.
fn wallpapers() -> Div {
    let pictures = crate::wallpaper::pictures();
    let mut row = div().flex().flex_row().gap(8.0_f32).pb(4.0_f32).overflow_x_scroll();
    for path in pictures {
        let chosen = memo({
            let path = path.clone();
            move || settings().with(|s| s.wallpaper.as_ref() == Some(&path))
        });
        let round = follow(move || if chosen.get() { 1.0 } else { 0.0 }, fast_spatial());
        let hovered = signal(false);
        let lift = follow(
            move || if hovered.get() { 1.0 } else { 0.0 },
            fast_spatial(),
        );
        let picked = path.clone();
        row = row.child(
            div()
                .w(80.0)
                .h(50.0)
                .flex_none()
                .relative()
                .on_hover(move |h| hovered.set(h))
                .on_click(move |_| {
                    let path = picked.clone();
                    settings().update(move |s| s.wallpaper = Some(path))
                })
                .dyn_style(move |s| s.scale(1.0 + 0.05 * lift.get()))
                .child(
                    div()
                        .size_full()
                        .overflow_hidden()
                        .dyn_style(move |s| s.rounded(10.0 + 18.0 * round.get()))
                        .child(img(path).size_full().object_fit(ObjectFit::Cover)),
                )
                .child(
                    div()
                        .absolute()
                        .inset(0.0)
                        .pointer_events_none()
                        .border(3.0_f32)
                        .dyn_style(move |s| {
                            let t = round.get();
                            s.rounded(10.0 + 18.0 * t)
                                .border_color(colors().primary.with_alpha(t.clamp(0.0, 1.0)))
                        }),
                ),
        );
    }
    row
}
