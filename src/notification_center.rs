//! The notification center, under the bell on the bar: Do not disturb, and what came, by app. An
//! app with more than one is a stack that fans out when clicked, and closes again when the panel
//! does. While it is open, pop-ups stay off the screen (`notify`).

use crate::control_center::section;
use crate::notify::{Group, Kind, card, group_by_app, icon_of, server};
use crate::placement::{AnchorPoint, BarPlacement, anchored_start};
use crate::theme::{
    TextStyle, colors, frosted_border, frosted_card_bg, frosted_panel_bg, frosted_panel_shadows,
    frosted_subcard_bg,
};
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui_md3e::components::{ButtonSize, ButtonStyle, styled_button, switch};
use anti_webui_md3e::icons;
use std::collections::HashSet;

const WIDTH: f32 = 396.0;
/// How far each card peeking out under the top of a stack goes past the one above it.
const PEEK: f32 = 8.0;
/// At most this many cards peek out under the top of a stack.
const MAX_PEEKING: usize = 2;
/// The radius of a notification's card (`notify::card`).
const CARD_RADIUS: f32 = 20.0;

/// The panel, under the island at `anchor` (or beside it on a vertical bar); without one, where the
/// Control Center opens.
pub fn panel(output: Output, anchor: Option<AnchorPoint>, at: BarPlacement) -> Div {
    let width = output.logical_size.width as f32;
    let height = output.logical_size.height as f32;
    // No higher than three quarters of the output; the list scrolls inside that.
    let tallest = height * 0.75;
    let (x, y) = anchor.map(|a| (a.x, a.y)).unwrap_or((width, height));
    let server = server();
    let groups = memo({
        let server = server.clone();
        move || {
            server
                .as_ref()
                .map(|s| group_by_app(&s.notifications()))
                .unwrap_or_default()
        }
    });
    let any = memo(move || groups.with(|g| !g.is_empty()));
    // Which stacks are fanned out, for this time the panel is open.
    let expanded = signal(HashSet::<String>::new());
    let top_height = signal(0.0f32);
    let list_height = memo(move || (tallest - 32.0 - 12.0 - top_height.get()).max(120.0));

    let panel = div().w(WIDTH);
    let panel = if at.is_vertical() {
        let top = signal(y);
        panel
            .dyn_style(move |s| s.mt(top.get()))
            .on_resized(move |_, h| top.set(anchored_start(y, h, height)))
    } else {
        panel.ml(anchored_start(x, WIDTH, width))
    };
    panel
        .flex()
        .flex_col()
        .gap(12.0_f32)
        .p(16.0_f32)
        .rounded(30.0_f32)
        .border(1.0_f32)
        .shadows(frosted_panel_shadows())
        .dyn_style(|s| {
            s.bg(frosted_panel_bg())
                .border_color(frosted_border())
                .text_color(colors().on_surface)
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(12.0_f32)
                .on_resized(move |_, h| top_height.set(h))
                .child(settle_in(0, header(server.clone(), any)))
                .child(settle_in(1, do_not_disturb(server.clone()))),
        )
        .child(settle_in(
            2,
            list(server.is_none(), groups, any, expanded, list_height),
        ))
}

/// The title, and a button that clears them all while there are any.
fn header(server: Option<NotificationServer>, any: Memo<bool>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(8.0_f32)
        .h(28.0)
        .px(6.0_f32)
        .child(sym(icons::NOTIFICATIONS, 18.0, |c| c.primary))
        .child(static_txt(TextStyle::TITLE_SMALL, "Notifications").flex_1())
        .child(
            show(
                move || any.get(),
                move || {
                    let server = server.clone();
                    styled_button(
                        "Clear all",
                        ButtonStyle::text().size(ButtonSize::ExtraSmall),
                    )
                    .on_click(move |_| {
                        if let Some(s) = &server {
                            s.clear();
                        }
                    })
                },
            )
            .enter(|s| s.opacity(0.0_f32).scale(0.8_f32))
            .exit(|s| s.opacity(0.0_f32).scale(0.8_f32))
            .transition(overshoot(320)),
        )
}

/// Do not disturb, as a row with a switch.
fn do_not_disturb(server: Option<NotificationServer>) -> Div {
    let available = server.is_some();
    let on = memo({
        let server = server.clone();
        move || server.as_ref().is_some_and(|s| s.do_not_disturb())
    });
    let binding = Binding::new(
        move || on.get(),
        move |v| {
            if let Some(s) = &server {
                s.set_do_not_disturb(v);
            }
        },
    );
    let row = section()
        .flex_row()
        .items_center()
        .gap(12.0_f32)
        .py(10.0_f32)
        .child(dyn_sym(
            move || {
                if on.get() {
                    icons::NOTIFICATIONS_OFF
                } else {
                    icons::NOTIFICATIONS_ACTIVE
                }
            },
            20.0,
            |c| c.on_surface_variant,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(0.0)
                .child(static_txt(TextStyle::LABEL_LARGE, "Do not disturb"))
                .child(
                    txt(TextStyle::LABEL_SMALL, move || {
                        if on.get() {
                            "Only urgent ones pop up".into()
                        } else {
                            "Off".into()
                        }
                    })
                    .dyn_style(|s| s.text_color(colors().on_surface_variant)),
                ),
        )
        .child(switch(binding));
    if available {
        row
    } else {
        row.opacity(0.45_f32).pointer_events_none()
    }
}

/// The groups, newest first, scrolling past `max_height`; with none, it says so.
fn list(
    elsewhere: bool,
    groups: Memo<Vec<Group<Notification>>>,
    any: Memo<bool>,
    expanded: Signal<HashSet<String>>,
    max_height: Memo<f32>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .dyn_style(move |s| s.max_h(max_height.get()))
                .child(
                    for_each(
                        move || groups.get(),
                        |g| g.key.clone(),
                        move |g| group_view(g.key, groups, expanded),
                    )
                    .enter(|s| s.opacity(0.0_f32).scale(0.9_f32))
                    .exit(|s| s.opacity(0.0_f32).translate_x(120.0_f32))
                    .moves(emphasized(320))
                    .transition(emphasized(300)),
                ),
        )
        .child(
            show(
                move || !any.get(),
                move || {
                    let (symbol, said) = if elsewhere {
                        (
                            icons::NOTIFICATIONS_PAUSED,
                            "Another app shows notifications",
                        )
                    } else {
                        (icons::NOTIFICATIONS_OFF, "No notifications")
                    };
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(8.0_f32)
                        .h(64.0)
                        .rounded(22.0_f32)
                        .border(1.0_f32)
                        .dyn_style(|s| s.bg(frosted_card_bg()).border_color(frosted_border()))
                        .child(sym(symbol, 20.0, |c| c.outline))
                        .child(
                            static_txt(TextStyle::BODY_MEDIUM, said)
                                .dyn_style(|s| s.text_color(colors().on_surface_variant)),
                        )
                },
            )
            .enter(|s| s.opacity(0.0_f32).scale(0.95_f32))
            .transition(emphasized(300)),
        )
}

/// One app's notifications: a card when it is one; else a header and a stack, or all of them when
/// the stack is fanned out.
fn group_view(
    key: String,
    groups: Memo<Vec<Group<Notification>>>,
    expanded: Signal<HashSet<String>>,
) -> Div {
    let items = memo({
        let key = key.clone();
        move || {
            groups.with(|gs| {
                gs.iter()
                    .find(|g| g.key == key)
                    .map(|g| g.items.clone())
                    .unwrap_or_default()
            })
        }
    });
    let stacked = memo(move || items.with(|i| i.len() > 1));
    let open = memo({
        let key = key.clone();
        move || expanded.with(|e| e.contains(&key))
    });
    let set_open = {
        let key = key.clone();
        move |to: bool| {
            let key = key.clone();
            expanded.update(move |e| {
                if to {
                    e.insert(key);
                } else {
                    e.remove(&key);
                }
            });
        }
    };
    let fan_out = set_open.clone();
    div()
        .flex()
        .flex_col()
        .gap(6.0_f32)
        .child(
            show(
                move || stacked.get(),
                move || stack_header(items, open, set_open.clone()),
            )
            .enter(|s| s.opacity(0.0_f32).translate_y(-6.0_f32))
            .transition(emphasized(260)),
        )
        // Every card: the only one, or all of a fanned-out stack, which fan out from the top.
        .child(show(
            move || !stacked.get() || open.get(),
            move || {
                div().flex().flex_col().child(
                    for_each(
                        move || items.get(),
                        |n| n.id,
                        |n| card(n, Kind::Listed).w_full().mb(8.0),
                    )
                    .appear()
                    .enter(|s| s.opacity(0.0_f32).translate_y(-28.0_f32).scale(0.96_f32))
                    .exit(|s| s.opacity(0.0_f32).translate_x(120.0_f32))
                    .moves(emphasized(320))
                    .transition(emphasized(340)),
                )
            },
        ))
        .child(
            show(
                move || stacked.get() && !open.get(),
                move || {
                    let fan_out = fan_out.clone();
                    stack(items, move || fan_out(true))
                },
            )
            .appear()
            .enter(|s| s.opacity(0.0_f32).scale(0.96_f32))
            .transition(overshoot(360)),
        )
}

/// The app, how many there are, a chevron that fans them out or gathers them, and a button that
/// clears them.
fn stack_header(
    items: Memo<Vec<Notification>>,
    open: Memo<bool>,
    set_open: impl Fn(bool) + Clone + 'static,
) -> Div {
    let newest = memo(move || items.with(|i| i.first().cloned()));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(8.0_f32)
        .h(28.0)
        .px(4.0_f32)
        .child(dyn_view(move || {
            newest.get().map(|n| icon_of(&n, 20.0)).unwrap_or_else(div)
        }))
        .child(
            txt(TextStyle::LABEL_LARGE, move || {
                let app = newest.with(|n| n.as_ref().map(|n| n.app_name.clone()));
                let count = items.with(Vec::len);
                match app {
                    Some(app) if !app.is_empty() => format!("{app} · {count}"),
                    _ => format!("{count} notifications"),
                }
            })
            .flex_1()
            .min_w(0.0)
            .overflow_hidden(),
        )
        .child(
            icon_btn(icons::EXPAND_MORE, 28.0, |c| c.on_surface_variant)
                .on_click(move |_| set_open(!untrack(|| open.get())))
                .dyn_style(move |s| s.rotate(if open.get() { 180.0_f32 } else { 0.0_f32 }))
                .transition_of([Prop::Rotate], emphasized(300)),
        )
        .child(
            icon_btn(icons::CLOSE, 28.0, |c| c.on_surface_variant).on_click(move |_| {
                if let Some(server) = server() {
                    for n in untrack(|| items.get()) {
                        server.remove(n.id);
                    }
                }
            }),
        )
}

/// The newest card, with the bottom edges of the next ones peeking out under it; a click fans them
/// out. The card's buttons and its close button still do what they do.
fn stack(items: Memo<Vec<Notification>>, fan_out: impl Fn() + 'static) -> Div {
    let newest = memo(move || items.with(|i| i.first().cloned()));
    let peeking = memo(move || items.with(|i| i.len().saturating_sub(1).min(MAX_PEEKING)));
    let mut wrapper = div()
        .flex()
        .flex_col()
        .mb(8.0)
        .cursor(CursorIcon::Pointer)
        .on_click(move |_| fan_out())
        .child(dyn_view(move || {
            newest
                .get()
                .map(|n| card(n, Kind::StackTop).w_full())
                .unwrap_or_else(div)
        }));
    // The cards are glass, so the ones under the newest are not drawn behind it: only the strip of
    // each that shows below the one above, the bottom of a card cut out of it.
    for k in 1..=MAX_PEEKING {
        let inset = PEEK * k as f32;
        wrapper = wrapper.child(
            show(
                move || peeking.get() >= k,
                move || {
                    div().relative().h(PEEK).mx(inset).overflow_hidden().child(
                        div()
                            .absolute()
                            .left(0.0)
                            .right(0.0)
                            .bottom(0.0)
                            .h(2.0 * CARD_RADIUS)
                            .rounded(CARD_RADIUS)
                            .border(1.0_f32)
                            .dyn_style(move |s| {
                                s.bg(frosted_subcard_bg())
                                    .border_color(frosted_border())
                                    .opacity(1.0 - 0.3 * k as f32)
                            }),
                    )
                },
            )
            .enter(|s| s.opacity(0.0_f32).translate_y(-PEEK))
            .exit(|s| s.opacity(0.0_f32).translate_y(-PEEK))
            .transition(emphasized(260)),
        );
    }
    wrapper
}
