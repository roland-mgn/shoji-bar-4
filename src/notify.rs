//! Being the notification daemon, when no one else is: notifications pop up at the top right as
//! cards that slide in, and stay in the notification center until they are cleared. Which of them
//! have been seen there, and which pop-ups to keep off the screen, is kept here: the server knows
//! neither. So is the history, as some apps leave only their latest with the server.

use crate::appinfo::{app_by_id, app_icon, icon_file};
use crate::panels::Panel;
use crate::theme::{
    TextStyle, colors, frosted_border, frosted_panel_bg, frosted_panel_shadows, frosted_subcard_bg,
};
use crate::ui::*;
use anti_webui::prelude::*;
use anti_webui::shell::Urgency;
use anti_webui::shell::prelude::*;
use anti_webui_md3e::components::{ButtonSize, ButtonStyle, styled_button};
use anti_webui_md3e::icons;
use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

thread_local! {
    static SERVER: OnceCell<Option<NotificationServer>> = const { OnceCell::new() };
    static TRACKING: Cell<Option<Tracking>> = const { Cell::new(None) };
}

/// The notification server, if this got the name on the bus.
pub fn server() -> Option<NotificationServer> {
    SERVER.with(|s| {
        s.get_or_init(|| match notification_server() {
            Ok(server) => Some(server),
            Err(e) => {
                eprintln!("shoji-bar-4: not showing notifications: {e}");
                None
            }
        })
        .clone()
    })
}

/// A notification as it came: one replaced under the same id is another, to be seen again.
pub(crate) type SeenKey = (u32, Instant);

/// What the dot on the bell and the grouping need to know of a notification.
pub(crate) trait Kept {
    fn seen_key(&self) -> SeenKey;
    fn critical(&self) -> bool;
    /// The name of the app it came from, as shown.
    fn app(&self) -> &str;
    /// What puts it with others: the app's desktop entry, else its name.
    fn group_key(&self) -> &str;
    /// Its title: for a message, who or what chat it is from.
    fn title(&self) -> &str;
    /// Not to be kept once it has shown.
    fn transient(&self) -> bool {
        false
    }
}

impl Kept for Notification {
    fn seen_key(&self) -> SeenKey {
        (self.id, self.received())
    }

    fn critical(&self) -> bool {
        self.urgency == Urgency::Critical
    }

    fn app(&self) -> &str {
        &self.app_name
    }

    fn group_key(&self) -> &str {
        match self.desktop_entry.as_deref() {
            Some(entry) if !entry.is_empty() => entry,
            _ => &self.app_name,
        }
    }

    fn title(&self) -> &str {
        &self.summary
    }

    fn transient(&self) -> bool {
        self.transient
    }
}

/// An app that withdraws a notification this soon after sending another did it to make room for
/// that one, not because it was read.
const MAKING_ROOM: Duration = Duration::from_secs(2);
/// An app that sends another with the same title this soon after withdrawing one withdrew it to
/// make room for that one.
const REPLACING: Duration = Duration::from_secs(1);
/// At most this many withdrawn ones are kept, the newest.
const MAX_WITHDRAWN: usize = 100;

/// Where a notification in the history stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Standing {
    /// The server has it.
    Live,
    /// Its app withdrew it to make room for the newer one with this id.
    MadeRoom(u32),
    /// Withdrawn at this time with the one with this id (itself, or the one it made room for), and
    /// not shown, unless another soon takes its place.
    Withdrawn(u32, Instant),
}

/// A notification in the history.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry<T> {
    n: T,
    standing: Standing,
}

/// The history after the server's list became `list`, the newest first.
///
/// Chat apps often leave only the latest message of a chat with the server: they withdraw the one
/// before it just after (Discord in Vesktop) or just before they send the next. Those stay here,
/// until the app withdraws the one that took their place and sends no other, as it does when the
/// chat is read. What is dismissed here is taken out of the history first (`dismiss`), so whatever
/// else has gone was withdrawn by its app.
pub(crate) fn reconcile<T: Kept + Clone>(
    history: &[Entry<T>],
    list: &[T],
    now: Instant,
) -> Vec<Entry<T>> {
    let id = |n: &T| n.seen_key().0;
    let received = |n: &T| n.seen_key().1;
    let live: HashSet<u32> = list.iter().map(id).collect();
    let newer = |old: &T, within: Duration, same_title: bool| {
        list.iter()
            .find(|n| {
                n.group_key() == old.group_key()
                    && received(n) > received(old)
                    && now.saturating_duration_since(received(n)) < within
                    && (!same_title || n.title() == old.title())
            })
            .map(id)
    };
    // Where those that are no longer the server's stand now; the ones that made room for them
    // follow.
    let moved: HashMap<u32, Standing> = history
        .iter()
        .filter(|e| !live.contains(&id(&e.n)) && !e.n.transient())
        .filter_map(|e| {
            let this = id(&e.n);
            let standing = match e.standing {
                Standing::Live => newer(&e.n, MAKING_ROOM, false)
                    .map_or(Standing::Withdrawn(this, now), Standing::MadeRoom),
                Standing::Withdrawn(by, at)
                    if by == this && now.saturating_duration_since(at) < REPLACING =>
                {
                    newer(&e.n, REPLACING, true).map_or(e.standing, Standing::MadeRoom)
                }
                _ => return None,
            };
            Some((this, standing))
        })
        .collect();
    let mut kept: Vec<Entry<T>> = history
        .iter()
        .filter(|e| !live.contains(&id(&e.n)))
        .filter_map(|e| {
            let standing = match e.standing {
                Standing::Live => *moved.get(&id(&e.n))?,
                Standing::MadeRoom(by) => moved.get(&by).copied().unwrap_or(e.standing),
                Standing::Withdrawn(by, _) => *moved.get(&by)?,
            };
            Some(Entry {
                n: e.n.clone(),
                standing,
            })
        })
        .collect();
    let newest_first = |a: &Entry<T>, b: &Entry<T>| received(&b.n).cmp(&received(&a.n));
    kept.sort_by(newest_first);
    kept.truncate(MAX_WITHDRAWN);
    kept.extend(list.iter().map(|n| Entry {
        n: n.clone(),
        standing: Standing::Live,
    }));
    kept.sort_by(newest_first);
    kept
}

/// Those of the history to be shown.
fn shown<T: Clone>(history: &[Entry<T>]) -> Vec<T> {
    history
        .iter()
        .filter(|e| !matches!(e.standing, Standing::Withdrawn(..)))
        .map(|e| e.n.clone())
        .collect()
}

/// All in the history, the newest first.
pub fn notifications() -> Vec<Notification> {
    tracking()
        .history
        .with(|h| shown(h))
}

/// Takes one out of the history, and off the screen.
pub fn dismiss(id: u32) {
    tracking().history.update(|h| h.retain(|e| e.n.id != id));
    if let Some(server) = server() {
        server.remove(id);
    }
}

/// Empties the history.
pub fn clear() {
    tracking().history.update(Vec::clear);
    if let Some(server) = server() {
        server.clear();
    }
}

/// Does an action of a notification. Its app no longer knows one it withdrew, so that does the
/// default action of the one that took its place: for a message, opening the same chat.
fn invoke(n: &Notification, key: &str) {
    let history = tracking().history;
    let (target, key) = history.with_untracked(|h| {
        let live = |id: u32| {
            h.iter()
                .find(|e| e.n.id == id && e.standing == Standing::Live)
                .map(|e| e.n.clone())
        };
        match h.iter().find(|e| e.n.id == n.id).map(|e| e.standing) {
            Some(Standing::MadeRoom(by)) => (live(by), "default"),
            _ => (Some(n.clone()), key),
        }
    });
    let Some(target) = target else {
        dismiss(n.id);
        return;
    };
    if !target.resident {
        // What made room for it has been answered with it.
        history.update(|h| {
            h.retain(|e| e.n.id != target.id && e.standing != Standing::MadeRoom(target.id))
        });
    }
    target.invoke(key);
}

/// What the notification center has shown and what it keeps off the screen.
#[derive(Clone, Copy)]
struct Tracking {
    /// The server's list, and those their apps withdrew for a newer one; the newest first.
    history: Signal<Vec<Entry<Notification>>>,
    /// Those that were in the list while the notification center was open.
    seen: Signal<HashSet<SeenKey>>,
    /// Pop-ups not to be shown: they were in the list while it was open.
    hushed: Signal<HashSet<u32>>,
    /// Those that had not been seen when it opened, or came while it was open, for this visit.
    fresh: Signal<HashSet<SeenKey>>,
}

fn tracking() -> Tracking {
    TRACKING.with(|t| {
        t.get().unwrap_or_else(|| {
            let (tracking, _) = create_root(|| {
                let tracking = Tracking {
                    history: signal(Vec::new()),
                    seen: signal(HashSet::new()),
                    hushed: signal(HashSet::new()),
                    fresh: signal(HashSet::new()),
                };
                watch_server(tracking);
                watch_center(tracking);
                tracking
            });
            t.set(Some(tracking));
            tracking
        })
    })
}

/// Keeps the history up with the server's list.
fn watch_server(t: Tracking) {
    let Some(server) = server() else {
        return;
    };
    let seen_for_ai = std::cell::RefCell::new(HashSet::<SeenKey>::new());
    effect(move || {
        let list = server.notifications();
        {
            let mut seen = seen_for_ai.borrow_mut();
            let live_keys: HashSet<SeenKey> = list.iter().map(Kept::seen_key).collect();
            for n in &list {
                if seen.insert(n.seen_key()) {
                    crate::ai_activities::ingest_notification(n);
                }
            }
            seen.retain(|k| live_keys.contains(k));
            crate::ai_activities::notifications_gone(|id| list.iter().any(|n| n.id == id));
        }
        let next = t
            .history
            .with_untracked(|h| reconcile(h, &list, Instant::now()));
        if t.history.with_untracked(|h| *h != next) {
            t.history.set(next);
        }
    });
}

/// While the notification center is open anywhere, all that is in it is seen and pops up no more;
/// what had not been seen when it opened, and what comes while it is open, is fresh.
fn watch_center(t: Tracking) {
    let open = memo(|| {
        crate::panels::current().is_some_and(|(_, p)| p == Panel::NotificationCenter)
    });
    let was_open = Cell::new(false);
    effect(move || {
        if !open.get() {
            was_open.set(false);
            return;
        }
        let Some(server) = server() else {
            return;
        };
        let list: Vec<Notification> = t.history.with(|h| shown(h));
        let popups: Vec<u32> = server.popups().iter().map(|n| n.id).collect();
        let keys: HashSet<SeenKey> = list.iter().map(Kept::seen_key).collect();
        let new: HashSet<SeenKey> = t
            .seen
            .with_untracked(|seen| keys.difference(seen).copied().collect());
        if was_open.replace(true) {
            if !new.is_empty() {
                t.fresh.update(|f| f.extend(new.iter().copied()));
            }
        } else {
            t.fresh.set(new.clone());
        }
        // What has gone from the list need not be remembered.
        if !new.is_empty() || t.seen.with_untracked(|s| s.len() != keys.len()) {
            t.seen.set(keys);
        }
        let hush: Vec<u32> = t
            .hushed
            .with_untracked(|h| popups.iter().copied().filter(|id| !h.contains(id)).collect());
        if !hush.is_empty() {
            t.hushed.update(|h| {
                h.retain(|id| list.iter().any(|n| n.id == *id));
                h.extend(hush);
            });
        }
    });
}

/// Whether any notification has not been seen in the notification center, and whether one of
/// those is critical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unseen {
    pub any: bool,
    pub urgent: bool,
}

pub(crate) fn unseen_in<T: Kept>(list: &[T], seen: &HashSet<SeenKey>) -> Unseen {
    list.iter()
        .filter(|n| !seen.contains(&n.seen_key()))
        .fold(Unseen::default(), |u, n| Unseen {
            any: true,
            urgent: u.urgent || n.critical(),
        })
}

/// What has not been seen, as it changes.
pub fn unseen() -> Unseen {
    let list = notifications();
    tracking().seen.with(|seen| unseen_in(&list, seen))
}

/// How many have not been seen, for `msg status`.
pub fn unseen_count() -> usize {
    let list = notifications();
    tracking()
        .seen
        .with_untracked(|seen| list.iter().filter(|n| !seen.contains(&n.seen_key())).count())
}

/// Whether one is fresh in the notification center: unseen when it opened, or come since.
pub fn is_fresh(key: SeenKey) -> bool {
    tracking().fresh.with(|f| f.contains(&key))
}

pub(crate) fn not_hushed<T: Kept>(popups: Vec<T>, hushed: &HashSet<u32>) -> Vec<T> {
    popups
        .into_iter()
        .filter(|n| !hushed.contains(&n.seen_key().0))
        .collect()
}

/// The pop-ups to be on the screen: the server's, less those promoted into Live Activities and
/// those the notification center took.
pub fn visible_popups(server: &NotificationServer) -> Vec<Notification> {
    let popups = server
        .popups()
        .into_iter()
        .filter(|n| !crate::live_activities::owns_notification(n))
        .collect();
    tracking().hushed.with(|h| not_hushed(popups, h))
}

/// The notifications of one app, the newest first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group<T> {
    pub key: String,
    pub app: String,
    pub items: Vec<T>,
}

/// The list by app, the group with the newest first. `list` is the newest first.
pub(crate) fn group_by_app<T: Kept + Clone>(list: &[T]) -> Vec<Group<T>> {
    let mut groups: Vec<Group<T>> = Vec::new();
    for n in list {
        match groups.iter_mut().find(|g| g.key == n.group_key()) {
            Some(g) => g.items.push(n.clone()),
            None => groups.push(Group {
                key: n.group_key().to_owned(),
                app: n.app().to_owned(),
                items: vec![n.clone()],
            }),
        }
    }
    groups
}

pub(crate) const WIDTH: f32 = 352.0;
/// At most this many pop up at once, the newest; the rest are in the notification center.
const MAX_POPUPS: usize = 3;

/// The cards, newest on top. Those below make room for a new one and close up after one that
/// goes, sliding to their places; `region` follows where the cards are.
pub fn popups(server: NotificationServer, region: Signal<InputRegion>) -> Div {
    div()
        .flex()
        .flex_col()
        .p(14.0_f32)
        .select_none()
        .on_resized(move |w, h| {
            // The last one can still be on its way out when the layer it was on is gone.
            if !region.is_alive() {
                return;
            }
            region.set(if h > 28.5 {
                InputRegion::Rects(vec![RectI::new(0, 0, w.ceil() as i32, h.ceil() as i32)])
            } else {
                InputRegion::Empty
            })
        })
        .child(
            for_each(
                move || visible_popups(&server).into_iter().take(MAX_POPUPS).collect(),
                |n| n.id,
                |n| card(n, Kind::Popup).mb(10.0),
            )
            .appear()
            .enter(|s| s.opacity(0.0_f32).translate_x(WIDTH * 0.6).scale(0.9_f32))
            .exit(|s| s.opacity(0.0_f32).translate_x(WIDTH * 0.6).scale(0.9_f32))
            .moves(emphasized(380))
            .transition(overshoot(480)),
        )
}

/// The icon of a notification: its picture, its app's icon, or a bell.
pub(crate) fn icon_of(n: &Notification, size: f32) -> Div {
    // `image-path` may be a file, a `file://` URL, or the name of an icon.
    let named = |name: &str| -> Option<std::path::PathBuf> {
        let name = name.strip_prefix("file://").unwrap_or(name);
        if name.is_empty() {
            None
        } else if name.starts_with('/') {
            Some(name.into())
        } else {
            icon_file(name, 64)
        }
    };
    let file = n
        .image_path
        .as_deref()
        .and_then(named)
        .or_else(|| named(&n.app_icon))
        .or_else(|| {
            n.desktop_entry
                .as_deref()
                .and_then(app_by_id)
                .and_then(|a| app_icon(&a, 64))
        });
    let frame = div().size(size).flex_none().rounded(size / 3.0).overflow_hidden();
    if let Some(picture) = n.image.clone() {
        frame.child(
            bitmap_view(move || Some(picture.clone()))
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
    } else if let Some(path) = file {
        frame.child(img(path).size_full().object_fit(ObjectFit::Contain))
    } else {
        frame
            .flex()
            .items_center()
            .justify_center()
            .dyn_style(|s| s.bg(colors().secondary_container))
            .child(sym(icons::NOTIFICATIONS, size / 2.0, |c| {
                c.on_secondary_container
            }))
    }
}

/// Where a card is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Popped up at the top right.
    Popup,
    /// In the notification center's list.
    Listed,
    /// On top of a stack in the notification center: a click on it fans the stack out, which the
    /// stack does, so it doesn't do the notification's default action.
    StackTop,
}

/// A notification as a card: its icon, who sent it, what it says, its actions and a close button.
/// In the notification center, one not seen before it opened has an edge in the primary color.
pub fn card(n: Notification, kind: Kind) -> Div {
    let popup = kind == Kind::Popup;
    let fresh_key = n.seen_key();
    let fresh = move || !popup && is_fresh(fresh_key);
    let urgent = n.urgency == Urgency::Critical;
    let when = n.received();
    let app = n.app_name.clone();
    let gone = n.id;
    let default = n.clone();
    let has_default = kind != Kind::StackTop && n.actions.iter().any(|(k, _)| k == "default");
    let mut actions = div().flex().flex_row().gap(8.0_f32).pt(4.0_f32);
    let mut any_action = false;
    for (key, label) in n.actions.clone() {
        if key == "default" {
            continue;
        }
        any_action = true;
        let n = n.clone();
        actions = actions.child(
            styled_button(label, ButtonStyle::tonal().size(ButtonSize::ExtraSmall)).on_click(
                move |e| {
                    e.stop_propagation();
                    invoke(&n, &key);
                    if !popup {
                        crate::panels::close();
                    }
                },
            ),
        );
    }
    let hovered = signal(false);
    let mut body = div()
        .w(WIDTH)
        .flex()
        .flex_col()
        .gap(6.0_f32)
        .p(14.0_f32)
        .rounded(20.0_f32)
        .border(1.0_f32)
        .overflow_hidden()
        .shadows(if popup {
            frosted_panel_shadows()
        } else {
            Vec::new()
        })
        .on_hover(move |h| hovered.set(h))
        .on_click(move |_| {
            if has_default {
                invoke(&default, "default");
                if !popup {
                    crate::panels::close();
                }
            }
        })
        .dyn_style(move |s| {
            let c = colors();
            if urgent {
                s.bg(c.error_container)
                    .border_color(c.error)
                    .text_color(c.on_error_container)
            } else if popup {
                s.bg(frosted_panel_bg())
                    .border_color(frosted_border())
                    .text_color(c.on_surface)
            } else {
                s.bg(frosted_subcard_bg())
                    .border_color(if fresh() {
                        c.primary.with_alpha(0.7)
                    } else {
                        frosted_border()
                    })
                    .text_color(c.on_surface)
            }
        })
        .transition_of([Prop::BorderColor], Transition::ms(300).ease_out())
        .child(
            div()
                .flex()
                .flex_row()
                .gap(12.0_f32)
                .child(icon_of(&n, 36.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(0.0)
                        .gap(2.0_f32)
                        .child(
                            txt(TextStyle::LABEL_SMALL, move || {
                                let ago = when.elapsed().as_secs();
                                let ago = match ago {
                                    0..60 => "now".to_owned(),
                                    60..3600 => format!("{} min", ago / 60),
                                    _ => format!("{} h", ago / 3600),
                                };
                                local_time(Every::Minute);
                                if app.is_empty() {
                                    ago
                                } else {
                                    format!("{app} · {ago}")
                                }
                            })
                            .dyn_style(move |s| s.opacity(0.75_f32)),
                        )
                        .child(
                            static_txt(TextStyle::TITLE_SMALL, n.summary.clone()).overflow_hidden(),
                        )
                        .child(
                            TextStyle::BODY_SMALL
                                .apply(div())
                                .max_h(48.0)
                                .overflow_hidden()
                                .dyn_style(move |s| s.opacity(0.85_f32))
                                .child(n.body_text()),
                        ),
                )
                .child(
                    icon_btn(icons::CLOSE, 28.0, |c| c.on_surface)
                        .on_click(move |e| {
                            e.stop_propagation();
                            dismiss(gone);
                        })
                        .dyn_style(move |s| {
                            s.opacity(if hovered.get() || !popup { 1.0 } else { 0.0_f32 })
                        })
                        .transition_of([Prop::Opacity], Transition::ms(150).ease_out()),
                ),
        );
    if any_action {
        body = body.child(actions);
    }
    pressable(body, |c| c.on_surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct N {
        id: u32,
        received: Instant,
        critical: bool,
        app: &'static str,
        entry: Option<&'static str>,
        title: &'static str,
    }

    impl Kept for N {
        fn seen_key(&self) -> SeenKey {
            (self.id, self.received)
        }
        fn critical(&self) -> bool {
            self.critical
        }
        fn app(&self) -> &str {
            self.app
        }
        fn title(&self) -> &str {
            self.title
        }
        fn group_key(&self) -> &str {
            self.entry.unwrap_or(self.app)
        }
    }

    fn n(id: u32, at: Instant, app: &'static str) -> N {
        N {
            id,
            received: at,
            critical: false,
            app,
            entry: None,
            title: "",
        }
    }

    #[test]
    fn groups_follow_the_newest_and_merge_by_entry_then_name() {
        let t = Instant::now();
        let mut chat = n(5, t, "Vesktop");
        chat.entry = Some("discord");
        let mut chat_old = n(2, t, "Discord");
        chat_old.entry = Some("discord");
        // Newest first, as the server gives them.
        let list = vec![chat, n(4, t, "notify-send"), n(3, t, "notify-send"), chat_old];
        let groups = group_by_app(&list);
        let shape: Vec<(&str, Vec<u32>)> = groups
            .iter()
            .map(|g| (g.key.as_str(), g.items.iter().map(|n| n.id).collect()))
            .collect();
        assert_eq!(
            shape,
            vec![("discord", vec![5, 2]), ("notify-send", vec![4, 3])]
        );
        // The group is named as its newest says.
        assert_eq!(groups[0].app, "Vesktop");
    }

    #[test]
    fn a_replaced_notification_is_unseen_again() {
        let t = Instant::now();
        let first = n(7, t, "app");
        let seen: HashSet<SeenKey> = [first.seen_key()].into();
        assert_eq!(unseen_in(&[first], &seen), Unseen::default());
        let replaced = n(7, t + Duration::from_secs(1), "app");
        assert_eq!(
            unseen_in(&[replaced], &seen),
            Unseen {
                any: true,
                urgent: false
            }
        );
    }

    #[test]
    fn only_an_unseen_critical_one_is_urgent() {
        let t = Instant::now();
        let mut low_battery = n(1, t, "upower");
        low_battery.critical = true;
        let chat = n(2, t, "chat");
        let seen: HashSet<SeenKey> = [low_battery.seen_key()].into();
        let list = [chat.clone(), low_battery.clone()];
        assert_eq!(
            unseen_in(&list, &seen),
            Unseen {
                any: true,
                urgent: false
            }
        );
        assert_eq!(
            unseen_in(&list, &HashSet::new()),
            Unseen {
                any: true,
                urgent: true
            }
        );
    }

    #[test]
    fn hushed_pop_ups_stay_off_the_screen() {
        let t = Instant::now();
        let popups = vec![n(3, t, "a"), n(2, t, "b"), n(1, t, "c")];
        let hushed: HashSet<u32> = [2].into();
        let ids: Vec<u32> = not_hushed(popups, &hushed).iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![3, 1]);
    }

    /// What is in the history, as ids.
    fn ids(history: &[Entry<N>]) -> Vec<u32> {
        shown(history).iter().map(|n| n.id).collect()
    }

    #[test]
    fn messages_withdrawn_for_the_next_stay_until_the_chat_is_read() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let msg = |id: u32| n(id, at(id as u64 * 10), "Vesktop");
        let mut history = reconcile(&[], &[msg(1)], at(10));
        for id in 2..=4 {
            // The next one comes, then the app withdraws the one before it.
            history = reconcile(&history, &[msg(id), msg(id - 1)], at(id as u64 * 10));
            history = reconcile(&history, &[msg(id)], at(id as u64 * 10));
        }
        assert_eq!(ids(&history), vec![4, 3, 2, 1]);
        // Reading the chat withdraws the last, and the others go with it.
        assert_eq!(ids(&reconcile(&history, &[], at(60))), Vec::<u32>::new());
    }

    #[test]
    fn one_withdrawn_for_no_newer_one_of_its_app_goes() {
        let t = Instant::now();
        let now = t + Duration::from_secs(60);
        let chat = n(1, t, "Vesktop");
        // One of another app, and one of the same app that came long before.
        let other = n(2, now, "mail");
        let long_ago = n(3, t + Duration::from_secs(5), "Vesktop");
        let list = [other.clone(), long_ago.clone(), chat];
        let history = reconcile(&[], &list, now);
        assert_eq!(ids(&reconcile(&history, &[other, long_ago], now)), vec![2, 3]);
    }

    #[test]
    fn one_dismissed_here_leaves_those_that_made_room_for_it() {
        let t = Instant::now();
        let (a, b) = (n(1, t, "Vesktop"), n(2, t + Duration::from_secs(1), "Vesktop"));
        let now = t + Duration::from_secs(1);
        let history = reconcile(&[], &[a], now);
        let mut history = reconcile(&history, &[b], now);
        assert_eq!(ids(&history), vec![2, 1]);
        history.retain(|e| e.n.id != 2);
        assert_eq!(ids(&reconcile(&history, &[], now)), vec![1]);
    }

    #[test]
    fn messages_withdrawn_just_before_the_next_come_back_with_it() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let msg = |id: u32, ms, title| N {
            title,
            ..n(id, at(ms), "Whatsie")
        };
        let mut history = reconcile(&[], &[msg(1, 0, "Brother")], at(0));
        for id in 2..=4 {
            let ms = id as u64 * 10_000;
            history = reconcile(&history, &[], at(ms));
            assert_eq!(ids(&history), Vec::<u32>::new());
            history = reconcile(&history, &[msg(id, ms + 20, "Brother")], at(ms + 20));
        }
        assert_eq!(ids(&history), vec![4, 3, 2, 1]);
        // The chat is read: neither another chat's message nor a later one brings them back.
        let read = reconcile(&history, &[], at(50_000));
        let other = reconcile(&read, &[msg(5, 50_020, "Someone")], at(50_020));
        assert_eq!(ids(&other), vec![5]);
        let later = reconcile(&read, &[msg(6, 55_000, "Brother")], at(55_000));
        assert_eq!(ids(&later), vec![6]);
    }
}
