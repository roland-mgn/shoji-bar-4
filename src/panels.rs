//! The panels that open over the desktop: the Control Center, the notification center, the
//! calendar, the launcher, the clipboard's history, what is playing and the question before
//! shutting down. At most one is open on an output. Each is a layer over all of the output that is there from when the
//! panel starts to open until it has finished closing; a click outside the panel closes it.

use crate::placement::{AnchorPoint, BarPlacement, PanelSide};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    ControlCenter,
    /// What came, under the bell on the bar.
    NotificationCenter,
    Calendar,
    Launcher,
    Clipboard,
    Power,
    /// What to share, when an app asks to record the screen (`shoji-bar-4 pick-source`).
    SourcePick,
    /// The islands of the Live Activities, which come out of their pills on the bar.
    LiveActivity,
}

impl Panel {
    pub(crate) const ALL: [Panel; 8] = [
        Self::ControlCenter,
        Self::NotificationCenter,
        Self::Calendar,
        Self::Launcher,
        Self::Clipboard,
        Self::Power,
        Self::SourcePick,
        Self::LiveActivity,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ControlCenter => "control-center",
            Self::NotificationCenter => "notification-center",
            Self::Calendar => "calendar",
            Self::Launcher => "launcher",
            Self::Clipboard => "clipboard",
            Self::Power => "power",
            Self::SourcePick => "source-pick",
            Self::LiveActivity => "live-activity",
        }
    }

    /// The panels a command may open; the source pick opens only with a question. The Control
    /// Center still answers to its old name, `quick-settings`.
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "quick-settings" {
            return Some(Self::ControlCenter);
        }
        Self::ALL
            .into_iter()
            .filter(|p| *p != Self::SourcePick)
            .find(|p| p.name() == name)
    }

    /// Whether it gives the focus to a field of its own as it opens.
    fn has_field(self) -> bool {
        // The source pick takes the keys itself, for its arrows and Enter.
        matches!(self, Self::Launcher | Self::Clipboard | Self::SourcePick)
    }

    fn centered(self) -> bool {
        matches!(
            self,
            Self::Launcher | Self::Clipboard | Self::Power | Self::SourcePick
        )
    }

    /// Whether the desktop around it is veiled (and so blurred by the compositor), for what is in
    /// the middle of the output.
    pub(crate) fn veiled(self) -> bool {
        self.centered()
    }

    /// Whether it opens next to the island it was opened from, which the bar moving takes away.
    fn anchored(self) -> bool {
        matches!(self, Self::NotificationCenter | Self::LiveActivity)
    }
}

/// Which Live Activity card(s) the anchored floating island surface renders.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LiveTarget {
    /// A single floating island card for the clicked top-bar pill.
    Activity(String),
    /// Only the overflowed islands beyond `inline_cap`, rendered as separate floating cards.
    Overflow(usize),
}

/// A panel invocation on one output. Anchored panels carry their invoking island's centre.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Invocation {
    output: String,
    panel: Panel,
    pub(crate) anchor: Option<AnchorPoint>,
    pub(crate) live_target: Option<LiveTarget>,
}

/// Which panel is open on which output, by connector name.
type Open = Signal<Option<Invocation>>;

thread_local! {
    static OPEN: Cell<Option<Open>> = const { Cell::new(None) };
}

fn state() -> Open {
    OPEN.with(|o| {
        o.get().unwrap_or_else(|| {
            let (s, _) = create_root(|| signal(None));
            o.set(Some(s));
            s
        })
    })
}

pub fn is_open(output: &Output, panel: Panel) -> bool {
    state().with(|s| {
        s.as_ref()
            .is_some_and(|o| o.output == output.name && o.panel == panel)
    })
}

pub fn toggle(output: &Output, panel: Panel) {
    toggle_with(output, panel, None);
}

pub fn toggle_at(output: &Output, panel: Panel, anchor: AnchorPoint) {
    toggle_with(output, panel, Some(anchor));
}

fn toggle_with(output: &Output, panel: Panel, anchor: Option<AnchorPoint>) {
    let now = is_open(output, panel);
    state().set((!now).then(|| Invocation {
        output: output.name.clone(),
        panel,
        anchor,
        live_target: (panel == Panel::LiveActivity).then_some(LiveTarget::Overflow(0)),
    }));
}

/// Opens/closes the anchored Live Activity dropdown; switching between two pills keeps it open
/// and smoothly re-anchors to the newly clicked pill in a single click.
pub fn toggle_live_activity(output: &Output, target: LiveTarget, anchor: AnchorPoint) {
    let same = state().with_untracked(|s| {
        s.as_ref().is_some_and(|o| {
            o.output == output.name
                && o.panel == Panel::LiveActivity
                && o.live_target.as_ref() == Some(&target)
        })
    });
    if same {
        state().set(None);
    } else {
        state().set(Some(Invocation {
            output: output.name.clone(),
            panel: Panel::LiveActivity,
            anchor: Some(anchor),
            live_target: Some(target),
        }));
    }
}

/// Whether an island is open on the output of that name.
pub fn is_live_target_open(output: &str, target: &LiveTarget) -> bool {
    state().with(|s| {
        s.as_ref()
            .is_some_and(|o| o.output == output && o.live_target.as_ref() == Some(target))
    })
}

/// Which island is open, on any output.
pub fn open_live_target() -> Option<LiveTarget> {
    state().with(|s| s.as_ref().and_then(|o| o.live_target.clone()))
}

/// Whether the Live Activity dropdown panel is currently open on any output.
pub fn is_live_activity_any_open() -> bool {
    state().with(|s| s.as_ref().is_some_and(|o| o.panel == Panel::LiveActivity))
}

pub fn open(output_name: &str, panel: Panel) {
    state().set(Some(Invocation {
        output: output_name.to_owned(),
        panel,
        anchor: None,
        live_target: (panel == Panel::LiveActivity).then_some(LiveTarget::Overflow(0)),
    }));
}

/// Opens the Live Activity surface directly to a specific island target (used by preview/CLI).
pub fn open_live_activity(output_name: &str, target: LiveTarget, anchor: Option<AnchorPoint>) {
    state().set(Some(Invocation {
        output: output_name.to_owned(),
        panel: Panel::LiveActivity,
        anchor,
        live_target: Some(target),
    }));
    carrying().set_if_changed(false);
}

pub fn close() {
    state().set(None);
    // The drag may have gone with what it was from, which then says nothing any more.
    carrying().set_if_changed(false);
}

/// Whether a file is being dragged out of an island, which needs the way to other programs free.
pub fn carrying() -> Signal<bool> {
    thread_local! {
        static CARRYING: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    }
    CARRYING.with(|c| {
        c.get().unwrap_or_else(|| {
            let (s, _) = create_root(|| signal(false));
            c.set(Some(s));
            s
        })
    })
}

/// Whether anything is open, and where.
pub fn current() -> Option<(String, Panel)> {
    state().get().map(|o| (o.output, o.panel))
}

/// The current invocation of one output and panel, including its optional anchor.
pub(crate) fn invocation(output: &Output, panel: Panel) -> Memo<Option<Invocation>> {
    let name = output.name.clone();
    memo(move || {
        state().with(|s| {
            s.as_ref()
                .filter(|o| o.output == name && o.panel == panel)
                .cloned()
        })
    })
}

/// A panel as it is when open, for pictures of it.
pub fn view(output: Output, panel: Panel) -> Div {
    let invocation = invocation(&output, panel);
    let wanted = memo(move || invocation.get().is_some());
    surface_at(
        output,
        panel,
        wanted,
        invocation,
        crate::placement::memoized(),
    )
}

fn place_panel(root: Style, panel: Panel, at: BarPlacement) -> Style {
    let clearance = at.clearance();
    match panel {
        Panel::ControlCenter => match at.side() {
            PanelSide::Below => root.items_end().justify_start().pt(clearance).pr(14.0_f32),
            PanelSide::Left => root.items_start().justify_end().pl(clearance).pb(14.0_f32),
            PanelSide::Right => root.items_end().justify_end().pr(clearance).pb(14.0_f32),
        },
        Panel::Calendar => match at.side() {
            PanelSide::Below => root.items_center().justify_start().pt(clearance),
            PanelSide::Left => root.items_start().justify_center().pl(clearance),
            PanelSide::Right => root.items_end().justify_center().pr(clearance),
        },
        // Next to the bar's island of it, which supplies the other coordinate.
        Panel::NotificationCenter | Panel::LiveActivity => match at.side() {
            PanelSide::Below => root.items_start().justify_start().pt(clearance),
            PanelSide::Left => root.items_start().justify_start().pl(clearance),
            PanelSide::Right => root.items_end().justify_start().pr(clearance),
        },
        Panel::Launcher | Panel::Clipboard | Panel::Power | Panel::SourcePick => {
            root.items_center().justify_center()
        }
    }
}

fn enter_motion(s: Style, panel: Panel, at: BarPlacement) -> Style {
    if panel.centered() {
        return s.opacity(0.0_f32).scale(0.8_f32).translate_y(40.0_f32);
    }
    let (x, y) = at.enter_offset();
    s.opacity(0.0_f32)
        .scale(0.7_f32)
        .translate_x(x)
        .translate_y(y)
}

fn exit_motion(s: Style, panel: Panel, at: BarPlacement) -> Style {
    if panel.centered() {
        return s.opacity(0.0_f32).scale(0.9_f32).translate_y(-8.0_f32);
    }
    let (x, y) = at.exit_offset();
    s.opacity(0.0_f32)
        .scale(0.9_f32)
        .translate_x(x)
        .translate_y(y)
}

/// All of the output, seen through: closes the islands when it is clicked. Their own layer takes the
/// pointer only on the islands, as ShojiWM blurs what is behind the part of it that does.
pub(crate) fn catcher() -> Div {
    div().size_full().on_click(|_| close())
}

/// All of the output: a catcher of clicks outside the panel, and the panel where it goes.
pub(crate) fn surface_at(
    output: Output,
    panel: Panel,
    wanted: Memo<bool>,
    invocation: Memo<Option<Invocation>>,
    placement: Memo<BarPlacement>,
) -> Div {
    let islands = (panel == Panel::LiveActivity).then(|| {
        crate::live_activity_panel::panel(output.clone(), invocation, untrack(|| placement.get()))
    });
    let content = move || match panel {
        Panel::ControlCenter => crate::control_center::panel(output.clone()),
        Panel::Calendar => crate::calendar::panel(),
        Panel::Launcher => crate::launcher::panel(output.clone()),
        Panel::Clipboard => crate::clipboard::panel(output.clone()),
        Panel::NotificationCenter => {
            let anchor = untrack(|| invocation.get()).and_then(|i| i.anchor);
            crate::notification_center::panel(output.clone(), anchor, untrack(|| placement.get()))
        }
        Panel::Power => crate::power_dialog::panel(),
        Panel::SourcePick => crate::source_picker::panel(),
        Panel::LiveActivity => unreachable!("it has its own way in and out, below"),
    };
    // Keys go to what has the focus, and with nothing focused not to here but to what holds it: the
    // panel takes the focus as it opens, for Escape. The launcher and the clipboard give it to their
    // search instead.
    let focus = node_ref();
    if !panel.has_field() {
        request_frame(move |_| focus.focus());
    }
    let mut root = div()
        .node_ref(focus)
        .focusable()
        .size_full()
        .relative()
        // Its own stacking context, so that the catcher below is behind the panel but not behind
        // this, which would take its clicks.
        .z_index(0)
        .flex()
        .flex_col()
        .select_none()
        .on_key_down(move |e| {
            // Out of a page of the Control Center first, then out of the panel.
            if e.key == Key::Named(NamedKey::Escape)
                && !(panel == Panel::ControlCenter && crate::control_center::back())
            {
                close();
            }
        });
    // What is clicked outside the islands is on a layer of its own (see `catcher`).
    if islands.is_none() {
        // Behind the panel (`absolute` alone would put it above): what is clicked outside it.
        root = root.child(div().absolute().inset(0.0).z_index(-1).on_click(move |_| {
            if untrack(|| wanted.get()) {
                close();
            }
        }));
    }
    // Where it is follows the bar, without what is in it being built again.
    // The scroll bars' color is inherited, so hiding them here hides them in all of the panel.
    let mut root = root.dyn_style(move |s| {
        let s = place_panel(s, panel, placement.get());
        if crate::settings::settings().with(|s| s.show_scrollbars) {
            s
        } else {
            s.scrollbar_color(Color::TRANSPARENT)
        }
    });
    if panel.anchored() {
        // It is put by the island it was opened from, which has just gone with the bar.
        let first = Cell::new(true);
        effect(move || {
            placement.get();
            if !first.replace(false) && untrack(|| wanted.get()) {
                close();
            }
        });
    }
    if panel.veiled() {
        // A veil over the desktop, so that the panel in the middle stands out.
        root = root.child(
            show(
                move || wanted.get(),
                || {
                    div()
                        .absolute()
                        .z_index(-1)
                        .inset(0.0)
                        .pointer_events_none()
                        .dyn_style(|s| s.bg(crate::theme::colors().scrim.with_alpha(0.18)))
                },
            )
            .appear()
            .enter(|s| s.opacity(0.0_f32))
            .exit(|s| s.opacity(0.0_f32))
            .transition(Transition::ms(300).ease_out()),
        );
    }
    if let Some(islands) = islands {
        return root.child(islands);
    }
    root.child(
        show(move || wanted.get(), content)
            .appear()
            .enter(move |s| enter_motion(s, panel, untrack(|| placement.get())))
            .exit(move |s| exit_motion(s, panel, untrack(|| placement.get())))
            .transition(crate::ui::overshoot(420)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anchor_belongs_to_its_invocation() {
        close();
        let output = Output {
            name: "DP-1".to_owned(),
            ..Default::default()
        };
        let anchor = AnchorPoint { x: 40.0, y: 320.0 };
        let ((), owner) = create_root(|| {
            toggle_at(&output, Panel::NotificationCenter, anchor);
            let opened = invocation(&output, Panel::NotificationCenter);
            assert_eq!(opened.get().and_then(|i| i.anchor), Some(anchor));

            // An IPC opening on another output must not reuse the old island's coordinates.
            open("DP-2", Panel::NotificationCenter);
            let other = Output {
                name: "DP-2".to_owned(),
                ..Default::default()
            };
            let opened = invocation(&other, Panel::NotificationCenter);
            assert_eq!(opened.get().and_then(|i| i.anchor), None);
        });
        owner.dispose();
        close();
    }

    #[test]
    fn the_control_center_answers_to_its_old_name() {
        assert_eq!(
            Panel::from_name("quick-settings"),
            Some(Panel::ControlCenter)
        );
        assert_eq!(
            Panel::from_name("control-center"),
            Some(Panel::ControlCenter)
        );
        assert_eq!(
            Panel::from_name("notification-center"),
            Some(Panel::NotificationCenter)
        );
        assert_eq!(Panel::from_name("source-pick"), None);
    }

    #[test]
    fn the_notification_center_opens_by_its_bell() {
        close();
        let output = Output {
            name: "DP-1".to_owned(),
            ..Default::default()
        };
        let bell = AnchorPoint { x: 1500.0, y: 18.0 };
        let ((), owner) = create_root(|| {
            toggle_at(&output, Panel::NotificationCenter, bell);
            let opened = invocation(&output, Panel::NotificationCenter);
            assert_eq!(opened.get().and_then(|i| i.anchor), Some(bell));
            // Opening the Control Center takes its place.
            toggle(&output, Panel::ControlCenter);
            assert!(!is_open(&output, Panel::NotificationCenter));
            assert!(is_open(&output, Panel::ControlCenter));
        });
        owner.dispose();
        close();
    }

    #[test]
    fn switching_live_activity_pills_reanchors_without_closing() {
        close();
        let output = Output {
            name: "DP-1".to_owned(),
            ..Default::default()
        };
        let a = AnchorPoint { x: 1100.0, y: 18.0 };
        let b = AnchorPoint { x: 1220.0, y: 18.0 };
        let ((), owner) = create_root(|| {
            toggle_live_activity(&output, LiveTarget::Activity("transfers".into()), a);
            assert!(is_live_target_open(
                "DP-1",
                &LiveTarget::Activity("transfers".into())
            ));
            toggle_live_activity(&output, LiveTarget::Activity("media".into()), b);
            assert!(is_live_target_open(
                "DP-1",
                &LiveTarget::Activity("media".into())
            ));
            assert!(!is_live_target_open(
                "DP-1",
                &LiveTarget::Activity("transfers".into())
            ));
            assert_eq!(
                invocation(&output, Panel::LiveActivity)
                    .get()
                    .and_then(|i| i.anchor),
                Some(b)
            );
            // Clicking the same pill again closes it.
            toggle_live_activity(&output, LiveTarget::Activity("media".into()), b);
            assert!(!is_open(&output, Panel::LiveActivity));
            toggle_live_activity(&output, LiveTarget::Overflow(2), a);
            assert!(is_live_target_open("DP-1", &LiveTarget::Overflow(2)));
        });
        owner.dispose();
        close();
    }
}
