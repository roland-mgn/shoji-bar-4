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
        .child(settle_in(5, live_activities_section()))
        .child(settle_in(6, scrolling_section()))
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

/// Per-producer toggles for top-bar Live Activities and restore button for session-hidden pills.
fn live_activities_section() -> Div {
    let hidden = memo(crate::live_activities::hidden_count);
    section()
        .child(heading(icons::BOLT, "Live Activities"))
        .child(switch_row(
            "Now Playing (media)",
            Binding::new(
                || settings().with(|s| s.live_activities.media),
                |on| settings().update(|s| s.live_activities.media = on),
            ),
        ))
        .child(switch_row(
            "AI assistants (Claude, Antigravity, Codex, Web)",
            Binding::new(
                || settings().with(|s| s.live_activities.ai),
                |on| settings().update(|s| s.live_activities.ai = on),
            ),
        ))
        .child(show(
            || settings().with(|s| s.live_activities.ai),
            || {
                div()
                    .pl(18.0_f32)
                    .flex()
                    .flex_col()
                    .gap(6.0_f32)
                    .child(switch_row(
                        "Antigravity",
                        Binding::new(
                            || settings().with(|s| s.live_activities.ai_antigravity),
                            |on| settings().update(|s| s.live_activities.ai_antigravity = on),
                        ),
                    ))
                    .child(switch_row(
                        "Claude Code",
                        Binding::new(
                            || settings().with(|s| s.live_activities.ai_claude_code),
                            |on| settings().update(|s| s.live_activities.ai_claude_code = on),
                        ),
                    ))
                    .child(switch_row(
                        "Claude Desktop",
                        Binding::new(
                            || settings().with(|s| s.live_activities.ai_claude_desktop),
                            |on| settings().update(|s| s.live_activities.ai_claude_desktop = on),
                        ),
                    ))
                    .child(switch_row(
                        "Codex",
                        Binding::new(
                            || settings().with(|s| s.live_activities.ai_codex),
                            |on| settings().update(|s| s.live_activities.ai_codex = on),
                        ),
                    ))
                    .child(switch_row(
                        "Zen Browser Web AIs",
                        Binding::new(
                            || settings().with(|s| s.live_activities.ai_web),
                            |on| settings().update(|s| s.live_activities.ai_web = on),
                        ),
                    ))
            },
        ))
        .child(switch_row(
            "Privacy & recording (screen, mic, camera)",
            Binding::new(
                || settings().with(|s| s.live_activities.privacy),
                |on| settings().update(|s| s.live_activities.privacy = on),
            ),
        ))
        .child(switch_row(
            "Downloads & transfers",
            Binding::new(
                || settings().with(|s| s.live_activities.progress),
                |on| settings().update(|s| s.live_activities.progress = on),
            ),
        ))
        .child(show(
            || settings().with(|s| s.live_activities.progress),
            || {
                div()
                    .pl(18.0_f32)
                    .flex()
                    .flex_col()
                    .gap(6.0_f32)
                    .child(switch_row(
                        "Zen Browser downloads",
                        Binding::new(
                            || settings().with(|s| s.live_activities.progress_zen),
                            |on| settings().update(|s| s.live_activities.progress_zen = on),
                        ),
                    ))
                    .child(switch_row(
                        "Dolphin & KDE file jobs",
                        Binding::new(
                            || settings().with(|s| s.live_activities.progress_kio),
                            |on| settings().update(|s| s.live_activities.progress_kio = on),
                        ),
                    ))
                    .child(switch_row(
                        "Steam downloads",
                        Binding::new(
                            || settings().with(|s| s.live_activities.progress_steam),
                            |on| settings().update(|s| s.live_activities.progress_steam = on),
                        ),
                    ))
                    .child(switch_row(
                        "pacman system updates",
                        Binding::new(
                            || settings().with(|s| s.live_activities.progress_pacman),
                            |on| settings().update(|s| s.live_activities.progress_pacman = on),
                        ),
                    ))
                    .child(switch_row(
                        "App progress notifications (D-Bus)",
                        Binding::new(
                            || settings().with(|s| s.live_activities.progress_dbus),
                            |on| settings().update(|s| s.live_activities.progress_dbus = on),
                        ),
                    ))
            },
        ))
        .child(switch_row(
            "Scriptable IPC activities",
            Binding::new(
                || settings().with(|s| s.live_activities.ipc),
                |on| settings().update(|s| s.live_activities.ipc = on),
            ),
        ))
        .child(switch_row(
            "Rust builds (cargo)",
            Binding::new(
                || settings().with(|s| s.live_activities.cargo),
                |on| settings().update(|s| s.live_activities.cargo = on),
            ),
        ))
        .child(switch_row(
            "Stopwatch",
            Binding::new(
                || settings().with(|s| s.live_activities.stopwatch),
                |on| settings().update(|s| s.live_activities.stopwatch = on),
            ),
        ))
        .child(switch_row(
            "NVIDIA RTX dGPU awake",
            Binding::new(
                || settings().with(|s| s.live_activities.gpu),
                |on| settings().update(|s| s.live_activities.gpu = on),
            ),
        ))
        .child(show(
            move || hidden.get() > 0,
            move || {
                let n = hidden.get();
                let label = if n == 1 {
                    "Restore 1 hidden activity".to_owned()
                } else {
                    format!("Restore {n} hidden activities")
                };
                styled_button(
                    label,
                    ButtonStyle::tonal()
                        .size(ButtonSize::ExtraSmall)
                        .icon(icons::VISIBILITY),
                )
                .on_click(|_| crate::live_activities::unhide_all())
            },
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
    let mut row = div()
        .flex()
        .flex_row()
        .gap(8.0_f32)
        .pb(4.0_f32)
        .overflow_x_scroll();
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
