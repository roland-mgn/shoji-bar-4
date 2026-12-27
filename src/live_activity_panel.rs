//! What is in the Live Activity islands. The drop of glass they are on, and how it moves, is
//! `liquid`'s.
//!
//! An island is rows separated by space on one sheet of glass. Clicking a row opens the app it is
//! about, so there are no buttons for that; what else can be done with it shows as bare glyphs at
//! the end of the row while the pointer is over it. Only what is over has real buttons, for the
//! file or the program it left.

use crate::ai_activities::{self, AiProvider, AiStep, AiStepStatus, AiTask, AiTaskState};
use crate::brand_icons::{
    CAMERA, CHECK, CLOSE, FOLDER, Glyph, MIC, OPEN, PAUSE, PLAY, SCREEN, VOLUME,
};
use crate::liquid;
use crate::live_activities::{
    self, parse_media_mpris_id, parse_media_stream_id, remove_ipc, resolve_icon,
    visible_activities,
};
use crate::live_graphs::{Speeds, pacman, speed_graph};
use crate::media_panel;
use crate::panels::{self, Invocation, LiveTarget};
use crate::placement::BarPlacement;
use crate::privacy::{self, CaptureEntry, CaptureKind};
use crate::programs;
use crate::theme::{LIVE_BLUE, LIVE_FAIL, TextStyle, live_faint, live_fg, live_muted};
use crate::transfers::{self, TransferItem, TransferSource, TransferStatus};
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use anti_webui_md3e::components::sized_icon;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

/// How long an island whose activity ended stays, in case it only changes.
const GONE_GRACE: Duration = Duration::from_millis(400);
/// How long the pointer rests on a session before all of a long checklist shows.
pub(crate) const UNFOLD_AFTER: Duration = Duration::from_millis(140);
/// The steps of a checklist that show without that.
const STEPS: usize = 7;

/// The ids an island is about.
fn ids_of(target: &LiveTarget) -> Vec<String> {
    let visible = visible_activities();
    match target {
        LiveTarget::Activity(id) => visible
            .into_iter()
            .map(|a| a.id)
            .filter(|x| x == id)
            .collect(),
        LiveTarget::Overflow(inline) => visible.into_iter().skip(*inline).map(|a| a.id).collect(),
    }
}

/// The islands of an output, over all of it.
pub fn panel(output: Output, invocation: Memo<Option<Invocation>>, at: BarPlacement) -> Div {
    let wanted = memo(move || invocation.with(|i| i.as_ref().and_then(|i| i.live_target.clone())));
    // It closes when what it shows is over.
    let empty = memo(move || wanted.with(|t| t.as_ref().is_some_and(|t| ids_of(t).is_empty())));
    effect(move || {
        if empty.get() {
            // Cancelled with this run, so by it not being empty anymore.
            set_timeout(GONE_GRACE, panels::close);
        }
    });
    let vertical = at.is_vertical();
    liquid::stage(
        output,
        wanted,
        move || {
            untrack(|| invocation.get())
                .and_then(|i| i.anchor)
                .map(|a| (a.x, a.y))
        },
        at,
        island,
        light,
        move |pill| live_activities::face(&pill, vertical),
    )
}

fn player_of(name: &str) -> Memo<Option<Player>> {
    let name = name.to_owned();
    memo(move || crate::now_playing::player(&name))
}

/// What shines through the glass of an island.
fn light(target: &LiveTarget) -> Option<Div> {
    let LiveTarget::Activity(id) = target else {
        return None;
    };
    if let Some(name) = parse_media_mpris_id(id) {
        return Some(media_panel::light(player_of(name), false));
    }
    let ai = AiProvider::from_slug(id.strip_prefix("ai:")?);
    Some(crate::aura::glow(std::array::from_fn(|i| {
        ai.shade(i as f32 / 3.0)
    })))
}

fn island(target: LiveTarget) -> Div {
    match target {
        LiveTarget::Activity(id) => body(&id, false),
        LiveTarget::Overflow(_) => {
            let ids = memo(move || ids_of(&target));
            div().w_full().flex().flex_col().child(
                for_each(move || ids.get(), Clone::clone, |id| body(&id, true))
                    .enter(|s| s.opacity(0.0_f32))
                    .exit(|s| s.opacity(0.0_f32))
                    .transition(apple_fluid(180)),
            )
        }
    }
}

fn body(id: &str, among_rows: bool) -> Div {
    if let Some(name) = parse_media_mpris_id(id) {
        let muted = live_activities::player_muted(name);
        return media_panel::player(player_of(name), muted, among_rows);
    }
    if let Some(stream) = parse_media_stream_id(id) {
        return stream_body(stream);
    }
    if let Some(slug) = id.strip_prefix("ai:") {
        return ai_body(slug.to_owned());
    }
    if let Some(ipc) = id.strip_prefix("ipc:") {
        return ipc_body(ipc.to_owned());
    }
    match id {
        "privacy" => privacy_body(),
        "transfers" => transfers_body(),
        crate::cargo_builds::ID => crate::cargo_builds::body(),
        crate::stopwatch::ID => crate::stopwatch::body(),
        _ => crate::gpu_island::body(),
    }
}

/// The space rows are in. A row reaches 8 px past what is in it, for its highlight.
pub(crate) fn rows() -> Div {
    div().w_full().flex().flex_col().gap(6.0_f32).p(10.0_f32)
}

/// A row, which brightens under the pointer and gives way when pressed. `f` is what a click does.
pub(crate) fn row(hovered: Signal<bool>, f: Option<Rc<dyn Fn()>>, content: Div) -> Div {
    let pressed = signal(false);
    let clickable = f.is_some();
    let light = follow(
        move || match (clickable, pressed.get(), hovered.get()) {
            (true, true, _) => 0.13f32,
            (true, _, true) => 0.07,
            _ => 0.0,
        },
        Transition::ms(150).ease_out(),
    );
    let node = content
        .w_full()
        .px(8.0_f32)
        .py(8.0_f32)
        .rounded(14.0_f32)
        .on_hover(move |h| hovered.set(h))
        .on_active(move |a| pressed.set(a))
        .dyn_style(move |s| s.bg(Color::WHITE.with_alpha(light.get())));
    let Some(f) = f else {
        return node;
    };
    squish(
        node.cursor(CursorIcon::Pointer).on_click(move |_| f()),
        move || pressed.get(),
        0.97,
    )
}

pub(crate) fn click(f: impl Fn() + 'static) -> Option<Rc<dyn Fn()>> {
    Some(Rc::new(f))
}

/// Something to do with a row, as a glyph.
pub(crate) type Action = (Glyph, Rc<dyn Fn()>);

pub(crate) fn action(glyph: Glyph, f: impl Fn() + 'static) -> Action {
    (glyph, Rc::new(f))
}

/// The end of a row's first line: `info`, and in its place the actions while the pointer is there.
pub(crate) fn end_of(
    hovered: Signal<bool>,
    info: Div,
    actions: impl Fn() -> Vec<Action> + 'static,
) -> Div {
    const EACH: f32 = 26.0;
    let actions = Rc::new(actions);
    let count = memo({
        let actions = actions.clone();
        move || actions().iter().map(|a| a.0).collect::<Vec<_>>()
    });
    let there = follow(
        move || {
            if hovered.get() && count.with(|c| !c.is_empty()) {
                1.0f32
            } else {
                0.0
            }
        },
        Transition::ms(140).ease_out(),
    );
    div()
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .flex_none()
        .h(20.0)
        .dyn_style(move |s| s.min_w(count.with(Vec::len) as f32 * EACH))
        .child(info.dyn_style(move |s| s.opacity(1.0 - there.get())))
        .child(
            div()
                .absolute()
                .right(-3.0_f32)
                .top(-3.0_f32)
                .flex()
                .flex_row()
                .dyn_style(move |s| {
                    let t = there.get();
                    let s = s.opacity(t).translate_x((1.0 - t) * 6.0);
                    if t > 0.3 { s } else { s.pointer_events_none() }
                })
                .child(dyn_view(move || {
                    count.get();
                    let mut row = div().flex().flex_row();
                    for (glyph, f) in untrack(|| actions()) {
                        row = row.child(bare_button(move || glyph, 18.0, || true, move || f()));
                    }
                    row
                })),
        )
}

/// `node`, which can be dragged to another program to give it a copy of `file`.
fn carries(node: Div, file: PathBuf) -> Div {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    node.draggable(move || {
        panels::carrying().set(true);
        DragData::new(()).files([&file])
    })
    .drag_preview(move |_: &()| {
        div()
            .h(32.0_f32)
            .max_w(260.0_f32)
            .px(14.0_f32)
            .flex()
            .items_center()
            .rounded(16.0_f32)
            .overflow_hidden()
            .bg(rgb(crate::theme::GLASS))
            .text_color(live_fg())
            .child(static_txt(TextStyle::COMPACT_LABEL, name.clone()))
    })
    .on_drag_end(|_| panels::carrying().set(false))
}

/// Something to do with what is over.
#[derive(Clone)]
pub(crate) struct Button {
    glyph: Glyph,
    says: String,
    f: Rc<dyn Fn()>,
    /// The file it gives when it is dragged somewhere.
    file: Option<PathBuf>,
}

impl Button {
    pub(crate) fn of_file(mut self, file: PathBuf) -> Self {
        self.file = Some(file);
        self
    }
}

pub(crate) fn button(glyph: Glyph, says: String, f: impl Fn() + 'static) -> Button {
    Button {
        glyph,
        says,
        f: Rc::new(f),
        file: None,
    }
}

/// The buttons under a row, which share its width. Without any there is nothing.
pub(crate) fn buttons(list: impl Fn() -> Vec<Button> + 'static) -> Div {
    let list = Rc::new(list);
    let says = memo({
        let list = list.clone();
        move || {
            let l = list();
            l.into_iter().map(|b| (b.glyph, b.says)).collect::<Vec<_>>()
        }
    });
    div().w_full().child(dyn_view(move || {
        if says.with(Vec::is_empty) {
            return div();
        }
        let mut row = div()
            .w_full()
            .flex()
            .flex_row()
            .gap(8.0_f32)
            .px(8.0_f32)
            .pt(4.0_f32)
            .pb(8.0_f32);
        for (i, b) in untrack(|| list()).into_iter().enumerate() {
            row = row.child(glass_button(b, i == 0));
        }
        row
    }))
}

fn glass_button(b: Button, first: bool) -> Div {
    let hovered = signal(false);
    let rest = if first { 0.15f32 } else { 0.08 };
    let light = follow(
        move || rest + if hovered.get() { 0.08 } else { 0.0 },
        Transition::ms(150).ease_out(),
    );
    let f = b.f;
    let node = pressable(
        div()
            .flex_1()
            .min_w(0.0)
            .h(32.0_f32)
            .px(12.0_f32)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(7.0_f32)
            .rounded(16.0_f32)
            .overflow_hidden()
            .cursor(CursorIcon::Pointer)
            .on_hover(move |h| hovered.set(h))
            .on_click(move |e| {
                e.stop_propagation();
                f();
            })
            .dyn_style(move |s| s.bg(Color::WHITE.with_alpha(light.get())))
            .child(b.glyph.view(14.0))
            .child(static_txt(TextStyle::COMPACT_LABEL, b.says)),
        |_| live_fg(),
    );
    match b.file {
        Some(file) => carries(node, file),
        None => node,
    }
}

pub(crate) fn title(f: impl Fn() -> String + 'static) -> Div {
    txt(TextStyle::LABEL_LARGE, f)
        .flex_1()
        .min_w(0.0)
        .overflow_hidden()
}

pub(crate) fn quiet(f: impl Fn() -> String + 'static) -> Div {
    txt(TextStyle::BODY_SMALL, f)
        .overflow_hidden()
        .dyn_style(|s| s.text_color(live_muted()))
}

/// Text at the end of a line, in the color of what it says.
pub(crate) fn end_text(f: impl Fn() -> (String, Color) + 'static) -> Div {
    let f = memo(f);
    txt(TextStyle::LABEL_MEDIUM, move || f.with(|x| x.0.clone()))
        .flex_none()
        .dyn_style(move |s| s.text_color(f.with(|x| x.1)))
}

pub(crate) fn line() -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(10.0_f32)
}

/// Which app an island is about, once and small: the pill that said it is not in the bar now.
pub(crate) fn caption(glyph: Glyph, name: String, end: impl Fn() -> String + 'static) -> Div {
    line()
        .px(8.0_f32)
        .pt(4.0_f32)
        .dyn_style(|s| s.text_color(live_muted()))
        .child(glyph.view(15.0))
        .child(static_txt(TextStyle::LABEL_MEDIUM, name).flex_1())
        .child(txt(TextStyle::LABEL_MEDIUM, end).flex_none())
}

// A second tab with sound.

fn stream_body(id: u32) -> Div {
    let a = audio();
    let stream = memo(move || a.streams().into_iter().find(|s| s.id == id));
    let art = media_panel::artwork_for(memo(move || {
        stream.with(|s| {
            s.as_ref()
                .and_then(|s| media_panel::art_query_for_title(&s.media_name))
        })
    }));
    let muted = memo(move || stream.with(|s| s.as_ref().is_some_and(|s| s.muted)));
    let held: Signal<Option<f32>> = signal(None);
    let volume = move || {
        held.get().unwrap_or_else(|| {
            stream.with(|s| {
                s.as_ref()
                    .map_or(0.0, |s| (s.volume as f32).clamp(0.0, 1.0))
            })
        })
    };
    let hovered = signal(false);
    let content = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(12.0_f32)
        .child(media_panel::cover(art, 52.0, 11.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(0.0)
                .child(
                    line()
                        .child(title(move || {
                            stream.with(|s| {
                                s.as_ref()
                                    .map(|s| media_panel::shown_title(&s.media_name))
                                    .unwrap_or_default()
                            })
                        }))
                        .child(end_of(
                            hovered,
                            end_text(move || {
                                if muted.get() {
                                    ("Muted".into(), rgb(LIVE_FAIL))
                                } else {
                                    (format!("{}%", (volume() * 100.0).round()), live_muted())
                                }
                            }),
                            move || {
                                vec![action(VOLUME, move || {
                                    if let Some(s) = untrack(|| stream.get()) {
                                        drop(s.set_muted(!s.muted));
                                    }
                                })]
                            },
                        )),
                )
                .child(apple_scrubber(
                    volume,
                    move || {
                        if muted.get() { live_muted() } else { live_fg() }
                    },
                    move || stream.with(Option::is_some),
                    move |p| held.set(p),
                    move |ratio| {
                        held.set(None);
                        if let Some(s) = untrack(|| stream.get()) {
                            drop(s.set_volume(ratio as f64));
                        }
                    },
                )),
        );
    rows().child(row(
        hovered,
        click(move || {
            if let Some(s) = untrack(|| stream.get()) {
                crate::browser_bridge::focus_media_stream(&s);
                panels::close();
            }
        }),
        content,
    ))
}

// Downloads.

fn transfers_body() -> Div {
    let items = memo(transfers::visible_items);
    let ids = memo(move || items.with(|l| l.iter().map(|i| i.id.clone()).collect::<Vec<_>>()));
    // By id, so that progress never builds a row again.
    rows().child(
        for_each(
            move || ids.get(),
            Clone::clone,
            move |id| transfer_row(id, items),
        )
        .enter(|s| s.opacity(0.0_f32))
        .exit(|s| s.opacity(0.0_f32))
        .transition(apple_fluid(200)),
    )
}

/// What a click on a transfer does.
fn open_transfer(it: &TransferItem) {
    match (it.source, &it.status, &it.dest_path) {
        (TransferSource::Zen | TransferSource::Kio, TransferStatus::Completed, Some(path)) => {
            transfers::open_file(path);
        }
        (TransferSource::Steam, ..) => transfers::open_steam_downloads(),
        (TransferSource::Pacman, ..) => transfers::focus_terminal(),
        (TransferSource::Dbus, ..) => {
            // What the notification would do when clicked, or else its first button.
            let key = it
                .dbus_actions
                .iter()
                .find(|(k, _)| k == "default")
                .or(it.dbus_actions.first());
            if let Some((key, _)) = key {
                transfers::invoke_dbus_action(it.native_id, key);
            }
        }
        (TransferSource::Zen, ..) => {
            focus_app("zen");
        }
        (TransferSource::Kio, ..) => {
            focus_app("dolphin");
        }
    }
    panels::close();
}

fn transfer_actions(it: &TransferItem) -> Vec<Action> {
    let mut out = Vec::new();
    let id = it.id.clone();
    match it.status {
        TransferStatus::Active | TransferStatus::Paused => {
            if it.can_pause {
                let glyph = if it.status == TransferStatus::Paused {
                    PLAY
                } else {
                    PAUSE
                };
                let id = id.clone();
                out.push(action(glyph, move || transfers::toggle_pause(&id)));
            }
            if it.can_cancel {
                out.push(action(CLOSE, move || transfers::cancel(&id)));
            }
        }
        TransferStatus::Completed | TransferStatus::Failed(_) => {
            if let Some(path) = it.dest_path.clone()
                && it.status == TransferStatus::Completed
            {
                out.push(action(FOLDER, move || {
                    transfers::show_in_folder(&path);
                    panels::close();
                }));
            }
            out.push(action(CLOSE, move || transfers::dismiss(&id)));
        }
    }
    out
}

fn transfer_row(id: String, items: Memo<Vec<TransferItem>>) -> Div {
    let item = memo(move || items.with(|l| l.iter().find(|i| i.id == id).cloned()));
    let of = move |f: fn(&TransferItem) -> String| {
        move || item.with(|i| i.as_ref().map(f).unwrap_or_default())
    };
    let hovered = signal(false);
    let first = move || line().child(title(of(|i| i.title.clone()))).child(end_of(
        hovered,
        end_text(move || {
            item.with(|i| {
                let Some(i) = i.as_ref() else {
                    return (String::new(), live_fg());
                };
                let says = match &i.status {
                    TransferStatus::Completed => "Done".into(),
                    TransferStatus::Failed(_) => "Failed".into(),
                    TransferStatus::Paused => "Paused".into(),
                    TransferStatus::Active => {
                        if let Some(p) = i.pacman {
                            match p.total {
                                Some(t) => format!("{} of {t}", p.processed),
                                None => i.compact_label.clone().unwrap_or_default(),
                            }
                        } else if let Some(s) = i.speed_bps.filter(|s| *s > 0) {
                            transfers::format_speed(s)
                        } else {
                            i.percent.map(|p| format!("{p}%")).unwrap_or_default()
                        }
                    }
                };
                let color = if i.status == TransferStatus::Active {
                    live_fg()
                } else {
                    i.accent()
                };
                (says, color)
            })
        }),
        move || item.with(|i| i.as_ref().map(transfer_actions).unwrap_or_default()),
    ));
    let going = memo(move || {
        item.with(|i| {
            i.as_ref().is_some_and(|i| {
                matches!(i.status, TransferStatus::Active | TransferStatus::Paused)
            })
        })
    });
    let eats = memo(move || item.with(|i| i.as_ref().is_some_and(|i| i.pacman.is_some())));
    // How it goes. Once it is done there is only its name and size.
    let picture = move || show(
        move || going.get(),
        move || {
            dyn_view(move || {
                if eats.get() {
                    return div().w_full().py(4.0_f32).child(pacman(false, move || {
                        item.with(|i| i.as_ref().and_then(|i| i.pacman))
                    }));
                }
                speed_graph(46.0, move || {
                    item.with(|i| match i.as_ref() {
                        Some(i) => Speeds {
                            trace: i.trace,
                            ratio: i.progress_ratio,
                            active: i.status == TransferStatus::Active,
                            accent: i.accent(),
                        },
                        None => Speeds {
                            trace: Default::default(),
                            ratio: Some(0.0),
                            active: false,
                            accent: rgb(LIVE_BLUE),
                        },
                    })
                })
            })
        },
    )
    .exit(|s| s.opacity(0.0_f32))
    .transition(apple_fluid(180));
    let last = move || line()
        .child(
            quiet(of(|i| match &i.status {
                TransferStatus::Failed(why) if !why.is_empty() => why.clone(),
                _ if i.pacman.is_some() => i.subtitle.clone(),
                _ => {
                    let size = i.size_line();
                    if size.is_empty() {
                        i.source.label().to_owned()
                    } else {
                        size
                    }
                }
            }))
            .flex_1()
            .min_w(0.0),
        )
        .child(quiet(of(|i| i.time_left().unwrap_or_default())).flex_none());
    // Its file, once it is there.
    let file = memo(move || {
        item.with(|i| {
            let i = i.as_ref()?;
            let path = PathBuf::from(i.dest_path.as_ref()?);
            (i.status == TransferStatus::Completed && path.exists()).then_some(path)
        })
    });
    let content = move || row(
        hovered,
        click(move || {
            if let Some(i) = untrack(|| item.get()) {
                open_transfer(&i);
            }
        }),
        div()
            .flex()
            .flex_col()
            .gap(4.0_f32)
            .child(first())
            .child(picture())
            .child(last()),
    );
    div()
        .w_full()
        .flex()
        .flex_col()
        // It can be dragged to where the file should go, as soon as there is one.
        .child(dyn_view(move || match file.get() {
            Some(path) => carries(content(), path),
            None => content(),
        }))
        .child(buttons(move || file.get().map(file_buttons).unwrap_or_default()))
}

/// What can be done with a file that has arrived.
fn file_buttons(path: PathBuf) -> Vec<Button> {
    let shown = path.clone();
    let folder = path.is_dir();
    let first = if programs::runs(&path) {
        button(PLAY, "Run".into(), move || {
            programs::run(&path);
            panels::close();
        })
    } else {
        let says = if folder { "Open folder" } else { "Open" };
        button(OPEN, says.into(), move || {
            transfers::open_file(&path.to_string_lossy());
            panels::close();
        })
    };
    let mut out = vec![first];
    if !folder {
        out.push(button(FOLDER, "Show in folder".into(), move || {
            transfers::show_in_folder(&shown.to_string_lossy());
            panels::close();
        }));
    }
    out
}

// AI assistants.

fn ai_body(slug: String) -> Div {
    let provider = AiProvider::from_slug(&slug);
    let tasks = memo(move || ai_activities::tasks_for_provider(&slug));
    let ids = memo(move || tasks.with(|l| l.iter().map(|t| t.task_id.clone()).collect::<Vec<_>>()));
    let accent = provider.accent();
    let asks = memo(move || tasks.with(|l| l.iter().any(AiTask::needs_input)));
    rows()
        .child(
            line()
                .px(8.0_f32)
                .pt(4.0_f32)
                .child(live_activities::breathing(
                    provider
                        .glyph()
                        .view(17.0)
                        .dyn_style(move |s| s.text_color(accent)),
                    move || asks.get(),
                ))
                .child(
                    static_txt(TextStyle::LABEL_MEDIUM, provider.display_name())
                        .flex_1()
                        .dyn_style(|s| s.text_color(live_muted())),
                )
                .child(quiet(move || match ids.with(Vec::len) {
                    0 | 1 => String::new(),
                    n => format!("{n} sessions"),
                })),
        )
        .child(
            for_each(
                move || ids.get(),
                Clone::clone,
                move |id| session_row(id, tasks),
            )
            .enter(|s| s.opacity(0.0_f32))
            .exit(|s| s.opacity(0.0_f32))
            .transition(apple_fluid(200)),
        )
}

fn session_row(id: String, tasks: Memo<Vec<AiTask>>) -> Div {
    let task = memo(move || tasks.with(|l| l.iter().find(|t| t.task_id == id).cloned()));
    let hovered = signal(false);
    let unfolded = signal(false);
    effect(move || {
        if hovered.get() {
            set_timeout(UNFOLD_AFTER, move || unfolded.set(true));
        } else {
            unfolded.set(false);
        }
    });
    let asks = memo(move || task.with(|t| t.as_ref().is_some_and(AiTask::needs_input)));
    let provider = untrack(|| task.with(|t| t.as_ref().map(|t| t.provider.clone())))
        .unwrap_or(AiProvider::ClaudeCode);
    let accent = provider.accent();
    let first = line()
        .child(title(move || {
            task.with(|t| t.as_ref().map(|t| t.title.clone()).unwrap_or_default())
        }))
        .child(end_of(
            hovered,
            end_text(move || {
                task.with(|t| {
                    let Some(t) = t.as_ref() else {
                        return (String::new(), live_fg());
                    };
                    let steps = t.step_progress().map(|(d, n)| format!("{d}/{n}"));
                    match &t.state {
                        AiTaskState::Working => (steps.unwrap_or_default(), accent),
                        AiTaskState::NeedsInput { .. } => ("?".into(), accent),
                        AiTaskState::Done => ("Done".into(), accent),
                    }
                })
            }),
            move || {
                task.with(|t| {
                    t.as_ref()
                        .map(|t| {
                            let (slug, id) = (t.provider.slug(), t.task_id.clone());
                            vec![action(CLOSE, move || {
                                ai_activities::remove_task(&slug, &id)
                            })]
                        })
                        .unwrap_or_default()
                })
            },
        ));
    // The question in full, or else what it is at, if there is no list to tell.
    let says = memo(move || {
        task.with(|t| {
            let Some(t) = t.as_ref() else {
                return String::new();
            };
            match &t.state {
                AiTaskState::NeedsInput { prompt, .. } if !prompt.is_empty() => prompt.clone(),
                AiTaskState::NeedsInput { kind, .. } => kind.label().to_owned(),
                _ if t.steps.is_empty() => t.focus.clone(),
                _ => String::new(),
            }
        })
    });
    let second = show(
        move || says.with(|s| !s.is_empty()),
        move || {
            dyn_view(move || {
                if asks.get() {
                    TextStyle::BODY_SMALL
                        .apply(div().w_full().min_w(0.0).child(text(move || says.get())))
                        .dyn_style(move |s| s.text_color(accent))
                } else {
                    quiet(move || says.get())
                }
            })
        },
    );
    let has_steps = memo(move || task.with(|t| t.as_ref().is_some_and(|t| !t.steps.is_empty())));
    let checklist = show(
        move || has_steps.get(),
        move || checklist(task, provider.clone(), unfolded),
    );
    row(
        hovered,
        click(move || {
            if let Some(t) = untrack(|| task.get()) {
                ai_activities::focus_task(&t);
                panels::close();
            }
        }),
        div()
            .flex()
            .flex_col()
            .gap(3.0_f32)
            .child(first)
            .child(second)
            .child(checklist),
    )
}

/// The steps around the current one.
fn window_of(current: usize, len: usize) -> std::ops::Range<usize> {
    let from = current
        .saturating_sub(STEPS / 2)
        .min(len.saturating_sub(STEPS));
    from..(from + STEPS).min(len)
}

/// The steps of a session. The last one is blurred if there are more, or the first one if those are
/// only before it. `all` shows them too.
fn checklist(task: Memo<Option<AiTask>>, provider: AiProvider, all: Signal<bool>) -> Div {
    let steps =
        memo(move || task.with(|t| t.as_ref().map(|t| t.steps.clone()).unwrap_or_default()));
    let shown = memo(move || {
        steps.with(|steps| {
            let current = steps
                .iter()
                .position(|s| s.status == AiStepStatus::InProgress)
                .or_else(|| steps.iter().position(|s| s.status == AiStepStatus::Pending))
                .unwrap_or(steps.len());
            if all.get() {
                0..steps.len()
            } else {
                window_of(current, steps.len())
            }
        })
    });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(4.0_f32)
        .pt(5.0_f32)
        .child(
            for_each(
                move || shown.get().collect::<Vec<_>>(),
                |i| *i,
                move |i| {
                    let provider = provider.clone();
                    let step = memo(move || steps.with(|s| s.get(i).cloned()));
                    let more = memo(move || {
                        let (shown, n) = (shown.get(), steps.with(Vec::len));
                        if shown.end < n {
                            i + 1 == shown.end
                        } else {
                            i == shown.start && i > 0
                        }
                    });
                    let unclear = follow(
                        move || if more.get() { 1.0f32 } else { 0.0 },
                        Transition::ms(180).ease_out(),
                    );
                    step_row(step, move || {
                        let last = steps.with(Vec::len).max(2) - 1;
                        provider.shade(i as f32 / last as f32)
                    })
                    .dyn_style(move |s| {
                        let u = unclear.get();
                        if u > 0.01 {
                            s.blur(2.6 * u).opacity(1.0 - 0.35 * u)
                        } else {
                            s
                        }
                    })
                },
            )
            .enter(|s| s.opacity(0.0_f32))
            .transition(apple_fluid(200))
            .moves(apple_fluid(200)),
        )
}

fn step_row(step: Memo<Option<AiStep>>, accent: impl Fn() -> Color + 'static) -> Div {
    let status = memo(move || {
        step.with(|s| s.as_ref().map(|s| s.status))
            .unwrap_or(AiStepStatus::Pending)
    });
    let mark = dyn_view(move || match status.get() {
        AiStepStatus::Done | AiStepStatus::Skipped => CHECK.view(12.0),
        AiStepStatus::Failed => CLOSE.view(12.0),
        AiStepStatus::InProgress => dot(8.0),
        AiStepStatus::Pending => dot(5.0),
    });
    line()
        .gap(9.0_f32)
        .child(div().flex_none().child(mark).dyn_style(move |s| {
            s.text_color(match status.get() {
                AiStepStatus::Done | AiStepStatus::InProgress => accent(),
                AiStepStatus::Skipped => live_muted(),
                AiStepStatus::Failed => rgb(LIVE_FAIL),
                AiStepStatus::Pending => live_faint().with_alpha(0.34),
            })
        }))
        .child(
            txt(TextStyle::BODY_SMALL, move || {
                step.with(|s| s.as_ref().map(|s| s.title.clone()).unwrap_or_default())
            })
            .flex_1()
            .min_w(0.0)
            .overflow_hidden()
            .dyn_style(move |s| {
                s.text_color(if status.get() == AiStepStatus::InProgress {
                    live_fg()
                } else {
                    live_muted()
                })
            }),
        )
}

/// A dot in the color of the text, in the space of a checklist's mark.
fn dot(size: f32) -> Div {
    div()
        .size(12.0)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .w(size)
                .h(size)
                .view_box(0.0, 0.0, 2.0, 2.0)
                .child(svg::path("M1 0A1 1 0 0 1 1 2A1 1 0 0 1 1 0Z").fill_current()),
        )
}

// What captures the screen, the camera or the microphone.

pub(crate) fn capture_glyph(kind: CaptureKind) -> Glyph {
    match kind {
        CaptureKind::Screen => SCREEN,
        CaptureKind::Camera => CAMERA,
        CaptureKind::Microphone => MIC,
    }
}

fn privacy_body() -> Div {
    let state = privacy::state();
    rows().child(dyn_view(move || {
        let mut col = div().flex().flex_col().gap(2.0_f32);
        for entry in state.with(|s| s.entries.clone()) {
            col = col.child(capture_row(entry));
        }
        col
    }))
}

fn capture_row(entry: CaptureEntry) -> Div {
    let CaptureEntry {
        kind,
        app,
        detail,
        started_at,
        muted,
        ..
    } = entry;
    let hovered = signal(false);
    let color = if muted {
        privacy::muted_color()
    } else {
        privacy::accent_for(kind)
    };
    let what = if detail.is_empty() || detail == app {
        kind.display_name().to_owned()
    } else {
        format!("{}, {detail}", kind.display_name())
    };
    let name = app.clone();
    row(
        hovered,
        click(move || {
            if focus_app(&app) {
                panels::close();
            }
        }),
        line()
            .child(
                capture_glyph(kind)
                    .view(20.0)
                    .dyn_style(move |s| s.text_color(color)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(0.0)
                    .child(title(move || name.clone()))
                    .child(quiet(move || what.clone())),
            )
            .child(end_of(
                hovered,
                end_text(move || {
                    if muted {
                        return ("Muted".into(), live_muted());
                    }
                    local_time(Every::Second);
                    let time = started_at.map(|t| format_elapsed(t.elapsed()));
                    (time.unwrap_or_default(), live_fg())
                }),
                move || {
                    if kind != CaptureKind::Microphone || audio().default_source().is_none() {
                        return Vec::new();
                    }
                    vec![action(MIC, || {
                        if let Some(mic) = audio().default_source() {
                            drop(mic.set_muted(!mic.muted));
                        }
                    })]
                },
            )),
    )
}

/// Shows the window of an app, by what its id or title has in it.
pub(crate) fn focus_app(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    let all = toplevels().all();
    let window = all
        .iter()
        .find(|t| t.app_id.to_ascii_lowercase().contains(&name))
        .or_else(|| {
            all.iter()
                .find(|t| t.title.to_ascii_lowercase().contains(&name))
        });
    if let Some(t) = window {
        drop(t.activate());
    }
    window.is_some()
}

// Scripts (`shoji-bar-4 msg activity`).

fn ipc_body(id: String) -> Div {
    let activity = memo(move || live_activities::list_ipc().into_iter().find(|a| a.id == id));
    let accent = move || {
        activity
            .with(|a| a.as_ref().and_then(|a| a.accent))
            .map_or(rgb(LIVE_BLUE), |c| live_activities::ensure_contrast(rgb(c)))
    };
    let icon = memo(move || activity.with(|a| a.as_ref().and_then(|a| a.icon.clone())));
    let runs = memo(move || activity.with(|a| a.as_ref().and_then(|a| a.cmd.clone())));
    let progress = memo(move || activity.with(|a| a.as_ref().and_then(|a| a.progress)));
    rows().child(dyn_view(move || {
        let hovered = signal(false);
        let cmd = runs.get();
        row(
            hovered,
            cmd.and_then(|cmd| {
                click(move || {
                    let _ = Command::new("sh").args(["-c", &cmd]).spawn();
                    panels::close();
                })
            }),
            div()
                .flex()
                .flex_col()
                .gap(4.0_f32)
                .child(
                    line()
                        .child(
                            div()
                                .flex_none()
                                .dyn_style(move |s| s.text_color(accent()))
                                .child(dyn_view(move || {
                                    sized_icon(resolve_icon(icon.get().as_deref()), 18.0)
                                })),
                        )
                        .child(title(move || {
                            activity
                                .with(|a| a.as_ref().map(|a| a.title.clone()).unwrap_or_default())
                        }))
                        .child(end_of(
                            hovered,
                            end_text(move || {
                                let says = activity.with(|a| {
                                    a.as_ref().map(|a| match a.progress {
                                        _ if !a.trailing.is_empty() => a.trailing.clone(),
                                        Some(p) => format!("{p}%"),
                                        None => String::new(),
                                    })
                                });
                                (says.unwrap_or_default(), live_fg())
                            }),
                            move || {
                                let id = activity.with(|a| a.as_ref().map(|a| a.id.clone()));
                                id.map(|id| {
                                    action(CLOSE, move || {
                                        remove_ipc(&id);
                                    })
                                })
                                .into_iter()
                                .collect()
                            },
                        )),
                )
                .child(show(
                    move || activity.with(|a| a.as_ref().is_some_and(|a| !a.body.is_empty())),
                    move || {
                        quiet(move || {
                            activity
                                .with(|a| a.as_ref().map(|a| a.body.clone()).unwrap_or_default())
                        })
                    },
                ))
                .child(show(
                    move || progress.with(Option::is_some),
                    move || {
                        let at = follow(
                            move || progress.get().unwrap_or(0).min(100) as f32,
                            Spring::from_ratio(110.0, 1.0),
                        );
                        div()
                            .w_full()
                            .h(3.0)
                            .mt(3.0_f32)
                            .rounded(1.5_f32)
                            .overflow_hidden()
                            .dyn_style(|s| s.bg(live_faint()))
                            .child(div().h_full().rounded(1.5_f32).dyn_style(move |s| {
                                s.w(Length::Percent(at.get().clamp(0.0, 100.0)))
                                    .bg(accent())
                            }))
                    },
                )),
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_checklist_shows_the_steps_around_the_current_one() {
        assert_eq!(window_of(0, 4), 0..4);
        assert_eq!(window_of(0, 20), 0..STEPS);
        assert_eq!(window_of(10, 20), 7..14);
        assert_eq!(window_of(20, 20), 13..20);
    }
}
