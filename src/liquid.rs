//! How a pill of the bar becomes an island and goes back, as one drop of glass.
//!
//! The island's layer draws a drop that starts exactly over the pill. Once it is there the pill
//! leaves the bar, and the others close the gap. Closing goes the other way: the pill's place opens
//! again with nothing in it, the drop shrinks into it, and then the pill is shown. While one island
//! takes another's place both drops move at once and stick together where they meet.
//!
//! What a drop looks like on the way comes only from how wide it is, so turning back halfway needs
//! nothing special.
//!
//! Two fingers pull an open island with them (`Swipe`): to the bar, which closes it, or along the
//! bar, which goes to the island beside it. Its handle does the first with the pointer.

use crate::live_activities;
use crate::panels::{self, LiveTarget};
use crate::placement::{BarPlacement, PANEL_EDGE, PanelSide, anchored_start};
use crate::theme::{GLASS, GLASS_ALPHA, GLASS_SHADOW, live_fg};
use crate::ui::apple_fluid;
use anti_webui::core::event::AXIS_MOTION_GAIN;
use anti_webui::core::geometry::{RectF, RectI};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 392.0;
const CORNER: f32 = 24.0;
/// How far the shadow and the overshoot go past a drop.
const REACH: f32 = 32.0;
/// Over how many pixels two drops reach for each other.
const STICK: f32 = 26.0;
/// The pill of the islands the bar has no room for.
pub const OVERFLOW: &str = "overflow";
/// What an island is taller than its content, for the handle at its end.
const HANDLE: f32 = 10.0;
/// Longer than any drop takes to land.
const LANDING_LIMIT: Duration = Duration::from_millis(900);

/// All of the motion's feel is here: stiffness, then how much it is held back (1 doesn't bounce).
mod feel {
    use anti_webui::prelude::Spring;

    /// The edge that goes away from the bar.
    pub fn lead() -> Spring {
        Spring::from_ratio(260.0, 0.80)
    }
    /// The edge next to the bar, which lets go later: the drop stretches first.
    pub fn trail() -> Spring {
        Spring::from_ratio(170.0, 0.92)
    }
    /// Along the bar.
    pub fn along() -> Spring {
        Spring::from_ratio(300.0, 0.84)
    }
    /// Back into the bar.
    pub fn home() -> Spring {
        Spring::from_ratio(620.0, 1.0)
    }
    /// The three first ones while one island takes another's place: shorter, and without a bounce.
    pub fn swap() -> [Spring; 3] {
        [
            Spring::from_ratio(580.0, 1.0),
            Spring::from_ratio(390.0, 1.0),
            Spring::from_ratio(620.0, 1.0),
        ]
    }
    /// An open island whose content got taller or shorter.
    pub fn resize() -> Spring {
        Spring::from_ratio(300.0, 0.94)
    }
    /// One that was pulled, but not far enough.
    pub fn back() -> Spring {
        Spring::from_ratio(420.0, 0.82)
    }

    /// How far an island goes for what a touchpad says: as far as the pointer would for the same.
    pub const FOLLOW: f32 = 1.0 / super::AXIS_MOTION_GAIN;
    /// How far the fingers go before it is clear which way.
    pub const LOCK: f32 = 6.0;
    /// The part of the way that is enough to go on when they let go.
    pub const ENOUGH: f32 = 1.0 / 3.0;
    /// Faster than this, in pixels a second, is enough too.
    pub const FLICK: f32 = 650.0;
    /// How much it still gives where there is nowhere to go.
    pub const TAUT: f32 = 0.22;
    /// How far its content goes along with it to the bar.
    pub const LIFT: f32 = 0.35;
}

/// Where an island is pulled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// To the bar.
    Home,
    /// Along the bar, to the next one.
    Along,
}

/// What two fingers, or the pointer on the handle, have done so far.
#[derive(Default)]
struct Swipe {
    way: Option<Way>,
    /// To the bar, and along it to the next island.
    by: (f32, f32),
    /// Where it was lately, for how fast it is.
    trail: VecDeque<(Instant, f32)>,
    /// It scrolls what is in the island, all of it.
    inside: bool,
}

impl Swipe {
    /// Goes on by so much. `Some` once it is clear which way: how far it is that way now.
    fn moved(&mut self, home: f32, along: f32, now: Instant) -> Option<(Way, f32)> {
        self.by.0 += home;
        self.by.1 += along;
        let way = *match &mut self.way {
            Some(way) => way,
            none => {
                if self.by.0.hypot(self.by.1) < feel::LOCK {
                    return None;
                }
                none.insert(if self.by.0.abs() >= self.by.1.abs() {
                    Way::Home
                } else {
                    Way::Along
                })
            }
        };
        let far = self.far(way);
        self.trail.push_back((now, far));
        while self
            .trail
            .front()
            .is_some_and(|(t, _)| now.saturating_duration_since(*t) > Duration::from_millis(90))
        {
            self.trail.pop_front();
        }
        Some((way, far))
    }

    fn far(&self, way: Way) -> f32 {
        match way {
            Way::Home => self.by.0,
            Way::Along => self.by.1,
        }
    }

    /// In pixels a second, 0 if the fingers rested before they left.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(first), Some(last)) = (self.trail.front(), self.trail.back()) else {
            return 0.0;
        };
        let took = last.0.saturating_duration_since(first.0).as_secs_f32();
        if took < 0.004 || now.saturating_duration_since(last.0) > Duration::from_millis(70) {
            return 0.0;
        }
        (last.1 - first.1) / took
    }
}

/// Whether what was pulled `far` out of `whole` goes on when it is let go at this speed.
fn goes_on(far: f32, speed: f32, whole: f32) -> bool {
    let (far, speed) = if far < 0.0 { (-far, -speed) } else { (far, speed) };
    if speed < -feel::FLICK * 0.5 {
        // It is on its way back.
        return false;
    }
    far > whole * feel::ENOUGH || (far > feel::LOCK * 2.0 && speed > feel::FLICK)
}

/// The island that is at `goal` with its far edge pulled `by` to its pill at `home`: the edge goes
/// with the fingers, and the rest follows slowly at first. The other way it only gives a little.
fn pulled_home(goal: RectF, home: RectF, by: f32, side: PanelSide) -> RectF {
    let (l, t, r, b) = (goal.x, goal.y, goal.x + goal.width, goal.y + goal.height);
    let (hl, ht, hr, hb) = (home.x, home.y, home.x + home.width, home.y + home.height);
    let whole = match side {
        PanelSide::Below => b - hb,
        PanelSide::Left => r - hr,
        PanelSide::Right => hl - l,
    }
    .max(1.0);
    let k = (by / whole).clamp(0.0, 1.0);
    let edge = if by < 0.0 {
        (by * feel::TAUT).max(-24.0)
    } else {
        by.min(whole)
    };
    let k = k * k;
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let (mut nl, nt, mut nr, mut nb) = (mix(l, hl), mix(t, ht), mix(r, hr), mix(b, hb));
    match side {
        PanelSide::Below => nb = b - edge,
        PanelSide::Left => nr = r - edge,
        PanelSide::Right => nl = l + edge,
    }
    RectF::new(nl, nt, (nr - nl).max(1.0), (nb - nt).max(1.0))
}

#[derive(ShaderParams, Clone, Copy)]
struct LiquidParams {
    rects: [[f32; 4]; 3],
    looks: [[f32; 4]; 3],
    glass: Color,
    glass_alpha: f32,
    shadow: f32,
    stick: f32,
}

static LIQUID: Shader<LiquidParams> =
    Shader::new("live-liquid", include_str!("shaders/liquid.wgsl"));

pub fn preload() {
    LIQUID.preload();
}

type Key = (String, String);

struct Pill {
    token: u64,
    node: NodeRef,
    /// Where the bar's own corner is on the output.
    offset: f32,
}

struct Shared {
    pills: RefCell<HashMap<Key, Pill>>,
    next: Cell<u64>,
    away: Signal<Vec<Key>>,
    landing: Signal<Vec<Key>>,
    areas: Signal<Vec<(String, RectI)>>,
}

fn shared() -> &'static Shared {
    thread_local! {
        static SHARED: Cell<Option<&'static Shared>> = const { Cell::new(None) };
    }
    SHARED.with(|cell| {
        cell.get().unwrap_or_else(|| {
            let (s, _) = create_root(|| {
                &*Box::leak(Box::new(Shared {
                    pills: RefCell::default(),
                    next: Cell::new(0),
                    away: signal(Vec::new()),
                    landing: signal(Vec::new()),
                    areas: signal(Vec::new()),
                }))
            });
            cell.set(Some(s));
            s
        })
    })
}

fn key(output: &str, pill: &str) -> Key {
    (output.to_owned(), pill.to_owned())
}

fn put(list: Signal<Vec<Key>>, k: &Key, there: bool) {
    if list.with_untracked(|l| l.contains(k)) != there {
        list.update(|l| {
            if there {
                l.push(k.clone());
            } else {
                l.retain(|x| x != k);
            }
        });
    }
}

/// Says that `node` is the pill of `pill`, for as long as the current owner lives.
pub fn register_pill(output: &Output, at: BarPlacement, pill: &str, node: NodeRef) {
    let s = shared();
    let token = s.next.replace(s.next.get() + 1);
    let k = key(&output.name, pill);
    let offset = if at.side() == PanelSide::Right {
        (output.logical_size.width - at.thickness()) as f32
    } else {
        0.0
    };
    s.pills.borrow_mut().insert(
        k.clone(),
        Pill {
            token,
            node,
            offset,
        },
    );
    on_cleanup(move || {
        let mut pills = shared().pills.borrow_mut();
        if pills.get(&k).is_some_and(|p| p.token == token) {
            pills.remove(&k);
        }
    });
}

/// Where a pill is on its output, once it has been laid out.
fn pill_rect(k: &Key) -> Option<RectF> {
    let (node, offset) = shared().pills.borrow().get(k).map(|p| (p.node, p.offset))?;
    let r = node.logical_rect()?;
    (r.width > 4.0 && r.height > 4.0).then(|| RectF::new(r.x + offset, r.y, r.width, r.height))
}

/// Whether the pill is an island now, and so not in the bar.
pub fn is_away(output: &str, pill: &str) -> bool {
    let k = key(output, pill);
    shared().away.with(|l| l.contains(&k))
}

/// Whether the pill has its place in the bar but its drop is still on the way to it.
pub fn is_landing(output: &str, pill: &str) -> bool {
    let k = key(output, pill);
    shared().landing.with(|l| l.contains(&k))
}

/// The parts of the output the islands are on, or none once the last one is back in the bar.
pub fn area(output: &str) -> Vec<RectI> {
    shared().areas.with(|a| {
        a.iter()
            .filter(|(o, _)| o == output)
            .map(|(_, r)| *r)
            .collect()
    })
}

/// What an island shows, and the pill it came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Shown {
    pill: String,
    target: LiveTarget,
}

/// One drop. There are only as many as the shader draws, used over and over.
#[derive(Clone, Copy)]
struct Drop {
    shown: Signal<Option<Shown>>,
    open: Signal<bool>,
    /// It takes the place of another one.
    swap: Signal<bool>,
    left: Animated<f32>,
    top: Animated<f32>,
    right: Animated<f32>,
    bottom: Animated<f32>,
    alpha: Animated<f32>,
    /// The pill's place in the bar.
    home: Signal<RectF>,
    /// Whether there is a pill at all.
    has_pill: Signal<bool>,
    /// The point of the bar the island hangs from.
    anchor: Signal<(f32, f32)>,
    /// How tall its content is, 0 before it has been laid out.
    height: Signal<f32>,
    /// Which way it is pulled now, and how far.
    held: Signal<Option<(Way, f32)>>,
    /// How far its content has gone along to the bar.
    lift: Animated<f32>,
    /// Whether its handle is an arrow: it is pressed, or the island is pulled to the bar.
    arrow: Signal<bool>,
}

impl Drop {
    fn new() -> Self {
        Self {
            shown: signal(None),
            open: signal(false),
            swap: signal(false),
            left: animated(0.0),
            top: animated(0.0),
            right: animated(0.0),
            bottom: animated(0.0),
            alpha: animated(0.0),
            home: signal(RectF::new(0.0, 0.0, 0.0, 0.0)),
            has_pill: signal(false),
            anchor: signal((0.0, 0.0)),
            height: signal(0.0),
            held: signal(None),
            lift: animated(0.0),
            arrow: signal(false),
        }
    }

    fn rect(&self) -> RectF {
        let (l, t) = (self.left.get(), self.top.get());
        RectF::new(
            l,
            t,
            (self.right.get() - l).max(1.0),
            (self.bottom.get() - t).max(1.0),
        )
    }

    /// 0 as a pill, 1 as an island.
    fn way(&self) -> f32 {
        let from = self.home.with(|h| h.width);
        let width = self.right.get() - self.left.get();
        ((width - from) / (WIDTH - from).max(1.0)).clamp(0.0, 1.0)
    }

    fn put(&self, r: RectF) {
        self.left.set(r.x);
        self.top.set(r.y);
        self.right.set(r.x + r.width);
        self.bottom.set(r.y + r.height);
    }

    fn off_by(&self, r: RectF) -> f32 {
        [
            self.left.get_untracked() - r.x,
            self.top.get_untracked() - r.y,
            self.right.get_untracked() - r.x - r.width,
            self.bottom.get_untracked() - r.y - r.height,
        ]
        .into_iter()
        .fold(0.0, |a, d| a.max(d.abs()))
    }

    fn go(&self, r: RectF, [left, top, right, bottom]: [Spring; 4]) {
        self.left.spring_to(r.x, left);
        self.top.spring_to(r.y, top);
        self.right.spring_to(r.x + r.width, right);
        self.bottom.spring_to(r.y + r.height, bottom);
    }
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The islands of one output.
#[derive(Clone)]
struct Stage {
    output: Rc<str>,
    size: (f32, f32),
    at: BarPlacement,
    tallest: f32,
    drops: [Drop; 3],
}

impl Stage {
    fn key(&self, shown: &Shown) -> Key {
        key(&self.output, &shown.pill)
    }

    /// Where the island of a drop goes.
    fn goal(&self, d: &Drop) -> RectF {
        let h = d.height.get().min(self.tallest).max(30.0) + HANDLE;
        let (x, y) = d.anchor.get();
        let clear = self.at.clearance();
        match self.at.side() {
            PanelSide::Below => RectF::new(anchored_start(x, WIDTH, self.size.0), clear, WIDTH, h),
            PanelSide::Left => RectF::new(clear, anchored_start(y, h, self.size.1), WIDTH, h),
            PanelSide::Right => RectF::new(
                self.size.0 - clear - WIDTH,
                anchored_start(y, h, self.size.1),
                WIDTH,
                h,
            ),
        }
    }

    /// Where one is that is held.
    fn pulled(&self, d: &Drop, goal: RectF, way: Way, by: f32) -> RectF {
        match (way, self.at.side()) {
            (Way::Home, side) => pulled_home(goal, d.home.get_untracked(), by, side),
            (Way::Along, PanelSide::Below) => RectF::new(goal.x - by, goal.y, goal.width, goal.height),
            (Way::Along, _) => RectF::new(goal.x, goal.y - by, goal.width, goal.height),
        }
    }

    /// The island beside the one of `d`.
    fn beside(&self, d: &Drop, step: isize) -> Option<LiveTarget> {
        let from = d.shown.with_untracked(|s| s.as_ref().map(|s| s.target.clone()))?;
        live_activities::neighbor(&self.output, &from, step)
    }

    /// Holds a drop where it is pulled to.
    fn hold(&self, d: &Drop, way: Way, by: f32) {
        let by = match way {
            Way::Home => {
                d.lift.set(by.max(0.0) * feel::LIFT);
                d.arrow.set_if_changed(by > 2.0);
                by
            }
            Way::Along if self.beside(d, 1).is_none() => by * feel::TAUT,
            Way::Along => by,
        };
        d.held.set(Some((way, by)));
    }

    /// Lets go of it: it goes on where it was pulled to, or back.
    fn let_go(&self, d: &Drop, way: Way, by: f32, speed: f32) {
        let goal = untrack(|| self.goal(d));
        let along = self.at.is_vertical();
        let whole = match way {
            Way::Home if along => goal.width,
            // No further for a very tall one.
            Way::Home => goal.height.min(360.0),
            Way::Along if along => goal.height.min(WIDTH),
            Way::Along => goal.width,
        };
        if goes_on(by, speed, whole) {
            match way {
                Way::Home if by > 0.0 => return panels::close(),
                Way::Along => {
                    if let Some(next) = self.beside(d, if by > 0.0 { 1 } else { -1 }) {
                        return panels::open_live_activity(&self.output, next, None);
                    }
                }
                Way::Home => {}
            }
        }
        d.lift.spring_to(0.0, feel::back());
        d.arrow.set(false);
        d.held.set(None);
    }

    fn opening(&self, swap: bool) -> [Spring; 4] {
        let [lead, trail, along] = if swap {
            feel::swap()
        } else {
            [feel::lead(), feel::trail(), feel::along()]
        };
        match self.at.side() {
            PanelSide::Below => [along, trail, along, lead],
            PanelSide::Left => [trail, along, lead, along],
            PanelSide::Right => [lead, along, trail, along],
        }
    }

    /// Where a drop comes from that has no pill: the edge of the bar, at `anchor`.
    fn edge(&self, anchor: Option<(f32, f32)>) -> RectF {
        let (w, h) = (90.0, 30.0);
        let t = self.at.thickness() as f32;
        let (x, y) = anchor.unwrap_or((self.size.0 - PANEL_EDGE - WIDTH / 2.0, self.size.1 / 2.0));
        match self.at.side() {
            PanelSide::Below => RectF::new(x - w / 2.0, t - h, w, h),
            PanelSide::Left => RectF::new(t - h, y - w / 2.0, h, w),
            PanelSide::Right => RectF::new(self.size.0 - t, y - w / 2.0, h, w),
        }
    }

    fn show(&self, target: LiveTarget, anchor: Option<(f32, f32)>) {
        let shown = Shown {
            pill: match &target {
                LiveTarget::Activity(id) => id.clone(),
                LiveTarget::Overflow(_) => OVERFLOW.to_owned(),
            },
            target,
        };
        // Before anything in the bar moves.
        let pill = pill_rect(&self.key(&shown));
        let mut swap = false;
        for d in &self.drops {
            let other = d
                .shown
                .with_untracked(|s| s.as_ref().is_some_and(|s| s.pill != shown.pill));
            if other && d.open.get_untracked() {
                swap = true;
                self.close(d);
            }
        }
        // On its way back into the bar, or already open: it turns around.
        let same = self.drops.iter().find(|d| {
            d.shown
                .with_untracked(|s| s.as_ref().is_some_and(|s| s.pill == shown.pill))
        });
        if let Some(d) = same {
            put(shared().landing, &self.key(&shown), false);
            d.shown.set_if_changed(Some(shown));
            d.lift.set(0.0);
            d.arrow.set(false);
            d.alpha.to(1.0, apple_fluid(120));
            d.swap.set(swap);
            d.open.set(true);
            return;
        }
        let d = match self
            .drops
            .iter()
            .find(|d| d.shown.with_untracked(Option::is_none))
        {
            Some(d) => d,
            // All are moving: the one nearest its pill is there already.
            None => {
                let nearest = self
                    .drops
                    .iter()
                    .min_by(|a, b| untrack(|| a.way().total_cmp(&b.way())))
                    .expect("there are three");
                self.finish(nearest);
                nearest.shown.set(None);
                nearest
            }
        };
        // One the bar has no room for comes out of the pill that stands for those.
        let home = pill
            .or_else(|| pill_rect(&key(&self.output, OVERFLOW)))
            .unwrap_or_else(|| self.edge(anchor));
        batch(|| {
            d.home.set(home);
            d.has_pill.set(pill.is_some());
            d.swap.set(swap);
            // Both pills change places in the bar at once, so that the one that comes back, and
            // all the others, go straight to where they will be. The drop looks just like the
            // pill still.
            if swap && pill.is_some() {
                put(shared().away, &self.key(&shown), true);
            }
            d.anchor
                .set((home.x + home.width / 2.0, home.y + home.height / 2.0));
            d.height.set(0.0);
            d.held.set(None);
            d.lift.set(0.0);
            d.arrow.set(false);
            d.put(home);
            d.alpha.set(if pill.is_some() { 1.0 } else { 0.0 });
            d.open.set(true);
            d.shown.set(Some(shown));
        });
        if pill.is_none() {
            d.alpha.to(1.0, apple_fluid(160));
        }
    }

    fn close(&self, d: &Drop) {
        let Some(shown) = d.shown.get_untracked() else {
            return;
        };
        let k = self.key(&shown);
        batch(|| {
            d.open.set(false);
            d.held.set(None);
            // Its place in the bar comes back at once, and it is shown once the drop is there.
            put(shared().landing, &k, true);
            put(shared().away, &k, false);
        });
        self.clone().land(*d, k, Instant::now(), 0, false);
    }

    /// Goes to the pill's place once the bar has made it, which takes a frame or two, and follows it
    /// if it still moves.
    fn land(self, d: Drop, k: Key, since: Instant, frames: u32, fading: bool) {
        request_frame(move |now| {
            if !d.open.is_alive()
                || d.open.get_untracked()
                || d.shown
                    .with_untracked(|s| s.as_ref().map(|s| self.key(s)) != Some(k.clone()))
            {
                return;
            }
            let took = now.saturating_duration_since(since);
            let mut fading = fading;
            match pill_rect(&k) {
                // Still from before.
                Some(_) if frames < 2 => {}
                Some(r) => {
                    let h = d.home.get_untracked();
                    let moved = (h.x - r.x).abs()
                        + (h.y - r.y).abs()
                        + (h.width - r.width).abs()
                        + (h.height - r.height).abs();
                    if moved > 0.4 || frames == 2 {
                        d.home.set(r);
                        d.go(r, [feel::home(); 4]);
                    }
                }
                // There is no pill to go back to: what it showed is over.
                None if took > Duration::from_millis(70) && !fading => {
                    fading = true;
                    d.go(d.home.get_untracked(), [feel::home(); 4]);
                    d.alpha.to(0.0, apple_fluid(180));
                }
                None => {}
            }
            let there = if fading {
                d.alpha.get_untracked() < 0.02
            } else {
                took > Duration::from_millis(70) && d.off_by(d.home.get_untracked()) < 0.6
            };
            if there || took > LANDING_LIMIT {
                self.finish(&d);
                // The bar shows the pill in a frame of its own; the drop stays until it has.
                request_frame(move |_| {
                    request_frame(move |_| {
                        if d.open.is_alive() && !d.open.get_untracked() {
                            d.shown.set(None);
                        }
                    });
                });
            } else {
                self.land(d, k, since, frames + 1, fading);
            }
        });
    }

    fn finish(&self, d: &Drop) {
        if let Some(shown) = d.shown.get_untracked() {
            let k = self.key(&shown);
            put(shared().landing, &k, false);
            put(shared().away, &k, false);
        }
    }

    fn leave(&self) {
        let of_here = |k: &Key| *k.0 == *self.output;
        let s = shared();
        for list in [s.away, s.landing] {
            if list.with_untracked(|l| l.iter().any(of_here)) {
                list.update(|l| l.retain(|k| !of_here(k)));
            }
        }
        self.set_area(Vec::new());
    }

    fn set_area(&self, rects: Vec<RectI>) {
        let areas = shared().areas;
        let mut next = areas.get_untracked();
        next.retain(|(o, _)| **o != *self.output);
        next.extend(rects.into_iter().map(|r| (self.output.to_string(), r)));
        areas.set_if_changed(next);
    }

    /// The glass of all the drops, in one box around them.
    fn glass(&self) -> Div {
        let drops = self.drops;
        let bounds = memo(move || {
            let mut b: Option<(f32, f32, f32, f32)> = None;
            for d in drops.iter().filter(|d| d.shown.with(Option::is_some)) {
                let r = d.rect();
                let (l, t, rr, bb) = b.unwrap_or((f32::MAX, f32::MAX, 0.0, 0.0));
                b = Some((
                    l.min(r.x),
                    t.min(r.y),
                    rr.max(r.x + r.width),
                    bb.max(r.y + r.height),
                ));
            }
            b.map(|(l, t, r, b)| {
                let (x, y) = ((l - REACH).floor(), (t - REACH).floor());
                (x, y, (r + REACH - x).ceil(), (b + REACH - y).ceil())
            })
            .unwrap_or((0.0, 0.0, 0.0, 0.0))
        });
        div()
            .absolute()
            .pointer_events_none()
            .dyn_style(move |s| {
                let (x, y, w, h) = bounds.get();
                s.left(x).top(y).w(w).h(h)
            })
            .fill(move || {
                let (x, y, ..) = bounds.get();
                let mut rects = [[0.0; 4]; 3];
                let mut looks = [[0.0; 4]; 3];
                let mut stick = 0.0f32;
                for (i, d) in drops.iter().enumerate() {
                    if d.shown.with(Option::is_none) {
                        continue;
                    }
                    let r = d.rect();
                    let way = d.way();
                    rects[i] = [r.x - x, r.y - y, r.width, r.height];
                    looks[i] = [
                        corner(&d.home.get(), way),
                        d.alpha.get().clamp(0.0, 1.0),
                        1.0 - smooth(0.05, 0.6, way),
                        0.0,
                    ];
                    if !d.open.get() {
                        // Not at the very start or end, where it would show as a jump.
                        stick = stick.max(smooth(0.0, 0.3, way) * smooth(0.0, 0.2, 1.0 - way));
                    }
                }
                LIQUID.params(LiquidParams {
                    rects,
                    looks,
                    glass: rgb(GLASS),
                    glass_alpha: GLASS_ALPHA,
                    shadow: GLASS_SHADOW,
                    stick: stick * STICK,
                })
            })
    }
}

fn corner(home: &RectF, way: f32) -> f32 {
    let pill = home.width.min(home.height) / 2.0;
    pill + (CORNER - pill) * way
}

/// The islands of an output: what `wanted` says, hanging from the bar at `anchor` if it has no
/// pill. `body` makes what is in an island, `light` what shines through its glass behind that, and
/// `face` what its pill shows.
pub fn stage(
    output: Output,
    wanted: Memo<Option<LiveTarget>>,
    anchor: impl Fn() -> Option<(f32, f32)> + 'static,
    at: BarPlacement,
    body: impl Fn(LiveTarget) -> Div + 'static,
    light: impl Fn(&LiveTarget) -> Option<Div> + 'static,
    face: impl Fn(String) -> Div + 'static,
) -> Div {
    let size = (
        output.logical_size.width as f32,
        output.logical_size.height as f32,
    );
    let scale = output.scale.max(1.0) as f32;
    let stage = Stage {
        output: output.name.as_str().into(),
        size,
        at,
        tallest: (size.1 * 0.86).max(260.0),
        drops: std::array::from_fn(|_| Drop::new()),
    };
    let body = Rc::new(body);
    let face = Rc::new(face);
    let light = Rc::new(light);

    {
        let stage = stage.clone();
        effect(move || {
            let target = wanted.get();
            untrack(|| match target {
                Some(t) => stage.show(t, anchor()),
                None => {
                    for d in stage.drops.iter().filter(|d| d.open.get_untracked()) {
                        stage.close(d);
                    }
                }
            });
        });
    }
    for d in stage.drops {
        let stage = stage.clone();
        let was_held = Cell::new(false);
        effect(move || {
            if d.shown.with(Option::is_none) || !d.open.get() || d.height.get() < 4.0 {
                return was_held.set(false);
            }
            let goal = stage.goal(&d);
            if let Some((way, by)) = d.held.get() {
                was_held.set(true);
                return untrack(|| batch(|| d.put(stage.pulled(&d, goal, way, by))));
            }
            untrack(|| {
                let settled = d.way() > 0.97;
                d.go(
                    goal,
                    if was_held.replace(false) {
                        [feel::back(); 4]
                    } else if settled {
                        [feel::resize(); 4]
                    } else {
                        stage.opening(d.swap.get())
                    },
                );
                // The pill goes once the drop has been drawn over it.
                if d.has_pill.get() {
                    let k = d.shown.with(|s| s.as_ref().map(|s| stage.key(s)));
                    request_frame(move |_| {
                        request_frame(move |_| {
                            if d.open.is_alive()
                                && d.open.get_untracked()
                                && let Some(k) = k
                            {
                                put(shared().away, &k, true);
                            }
                        });
                    });
                }
            });
        });
    }
    {
        let stage = stage.clone();
        effect(move || {
            let rects = stage
                .drops
                .iter()
                .filter(|d| d.shown.with(Option::is_some))
                .flat_map(|d| {
                    let goal = stage.goal(d);
                    // One that is pulled aside is there too. Where it was stays, or the pointer
                    // would leave the layer and the fingers with it.
                    let aside = d
                        .held
                        .get()
                        .filter(|(way, _)| *way == Way::Along)
                        .map(|(way, by)| stage.pulled(d, goal, way, by));
                    [Some(goal), aside].into_iter().flatten().map(|r| {
                        RectI::new(
                            r.x.floor() as i32,
                            r.y.floor() as i32,
                            r.width.ceil() as i32,
                            r.height.ceil() as i32,
                        )
                    })
                })
                .collect();
            untrack(|| stage.set_area(rects));
        });
    }
    {
        let stage = stage.clone();
        on_cleanup(move || stage.leave());
    }

    let mut root = div().absolute().inset(0.0).child(stage.glass());
    for d in stage.drops {
        let (body, light, face) = (body.clone(), light.clone(), face.clone());
        let stage = stage.clone();
        root = root.child(for_each(
            move || d.shown.get().into_iter().collect::<Vec<_>>(),
            Clone::clone,
            move |shown: Shown| {
                let light = light(&shown.target);
                drop_view(&stage, d, scale, light, body(shown.target), face(shown.pill))
            },
        ));
    }
    root
}

/// What is in a drop, cut to its shape: the island and, near the bar, the pill's own look.
fn drop_view(
    stage: &Stage,
    d: Drop,
    scale: f32,
    light: Option<Div>,
    body: Div,
    face: Div,
) -> Div {
    let tallest = stage.tallest;
    let scrolled = Rc::new(Cell::new(0.0f32));
    let fade = follow(
        move || if d.open.get() { 1.0f32 } else { 0.0 },
        Transition::ms(110).ease_out(),
    );
    let clear = memo(move || smooth(0.45, 0.95, d.way()).min(fade.get()));
    // As large as the glass at every moment and cut by its corners, which the box of what is in it,
    // with a width of its own, is not.
    let light = light.map(|light| {
        div()
            .absolute()
            .inset(0.0)
            .pointer_events_none()
            .dyn_style(move |s| s.opacity(smooth(0.25, 0.9, d.way()).min(fade.get())))
            .child(light)
    });
    let mut view = div()
        .absolute()
        .overflow_hidden()
        .on_click(|e| e.stop_propagation())
        .on_scroll(two_fingers(stage.clone(), d, scale, scrolled.clone()))
        .dyn_style(move |s| {
            let r = d.rect();
            s.left(r.x)
                .top(r.y)
                .w(r.width)
                .h(r.height)
                .rounded(corner(&d.home.get(), d.way()))
                .opacity(d.alpha.get().clamp(0.0, 1.0))
                .text_color(live_fg())
        });
    if let Some(light) = light {
        view = view.child(light);
    }
    view.child(
        div()
            .absolute()
            .w(WIDTH)
            .dyn_style(move |s| {
                let c = clear.get();
                let lift = d.lift.get();
                // Fainter the closer it is pulled to the bar.
                let gone = (lift / feel::LIFT / d.height.get().max(60.0)).clamp(0.0, 1.0);
                let s = s
                    .top(-lift)
                    .left((d.right.get() - d.left.get() - WIDTH) / 2.0)
                    .opacity(c * (1.0 - 0.75 * gone));
                let s = if c > 0.98 { s } else { s.blur((1.0 - c) * 7.0) };
                if c > 0.5 { s } else { s.pointer_events_none() }
            })
            .child(
                div()
                    .w_full()
                    .max_h(tallest)
                    .overflow_y_scroll()
                    .on_scrolled(move |at| scrolled.set(at.y as f32))
                    .child(
                    div()
                        .w_full()
                        .flex_none()
                        .child(body)
                        .on_resized(move |_, h| {
                            if h > 4.0 {
                                d.height.set_if_changed(h);
                            }
                        }),
                ),
            ),
    )
    .child(handle(stage.clone(), d, scale).dyn_style(move |s| {
        let c = clear.get();
        // The arrow goes a part of the way with the island, so that a quick click shows it too.
        let s = s.opacity(if d.arrow.get() {
            smooth(0.3, 0.85, d.way())
        } else {
            c
        });
        if c > 0.5 { s } else { s.pointer_events_none() }
    }))
    .child(
        div()
            .absolute()
            .top(0.0_f32)
            .left(0.0_f32)
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .pointer_events_none()
            .dyn_style(move |s| {
                let there = d.has_pill.get();
                s.h(d.home.with(|h| h.height)).opacity(if there {
                    1.0 - smooth(0.0, 0.28, d.way())
                } else {
                    0.0
                })
            })
            .child(face),
    )
}

/// How far a movement on the output goes to the bar, and along it to the next island.
fn ways(at: BarPlacement, right: f32, down: f32) -> (f32, f32) {
    match at.side() {
        PanelSide::Below => (-down, -right),
        PanelSide::Left => (-right, -down),
        PanelSide::Right => (right, -down),
    }
}

/// Pulls the island of `d` along with two fingers on it. `scrolled` is how far down its content is.
fn two_fingers(
    stage: Stage,
    d: Drop,
    scale: f32,
    scrolled: Rc<Cell<f32>>,
) -> impl Fn(&ScrollEvent) + 'static {
    let swipe = RefCell::new(Swipe::default());
    move |e| {
        if e.source != ScrollSource::Touchpad {
            return;
        }
        let now = Instant::now();
        let mut sw = swipe.borrow_mut();
        match e.phase {
            ScrollPhase::Began | ScrollPhase::Moved => {
                if e.phase == ScrollPhase::Began {
                    *sw = Swipe::default();
                }
                // Not one that still opens, or closes.
                if sw.inside || !untrack(|| d.open.get() && (sw.way.is_some() || d.way() > 0.97)) {
                    return;
                }
                let px = |v: f32| v / scale * feel::FOLLOW;
                let undecided = sw.way.is_none();
                // What scrolls goes against what the numbers say.
                let (home, along) = ways(stage.at, -px(e.delta_x), -px(e.delta_y));
                let Some((way, far)) = sw.moved(home, along, now) else {
                    return e.stop_propagation();
                };
                if undecided {
                    let vertical = (way == Way::Home) != stage.at.is_vertical();
                    let room = d.height.get_untracked() - stage.tallest;
                    let down = e.delta_y > 0.0;
                    if vertical
                        && room > 1.0
                        && (if down { scrolled.get() < room - 1.0 } else { scrolled.get() > 1.0 })
                    {
                        sw.inside = true;
                        return;
                    }
                }
                e.stop_propagation();
                drop(sw);
                stage.hold(&d, way, far);
            }
            ScrollPhase::Lifted { .. } => {
                let held = sw.way.filter(|_| !sw.inside);
                if let Some(way) = held {
                    let (far, speed) = (sw.far(way), sw.speed(now));
                    drop(sw);
                    e.stop_propagation();
                    if untrack(|| d.held.get()).is_some() {
                        stage.let_go(&d, way, far, speed);
                    }
                }
            }
            // It has gone where it goes.
            _ if sw.way.is_some() && !sw.inside => e.stop_propagation(),
            _ => {}
        }
    }
}

/// The line at the end of an island. It gets longer and brighter under the pointer, and bends to an
/// arrow to the bar when it is pressed. A click closes the island, and it can be pulled there too.
fn handle(stage: Stage, d: Drop, scale: f32) -> Div {
    let hovered = signal(false);
    let from = Rc::new(Cell::new(None::<(f32, f32)>));
    let swipe = Rc::new(RefCell::new(Swipe::default()));
    let on = |is: bool| if is { 1.0f32 } else { 0.0 };
    let lit = follow(
        move || on(hovered.get() || d.arrow.get()),
        Spring::from_ratio(420.0, 0.8),
    );
    let bent = follow(
        move || on(d.arrow.get()),
        Spring::from_ratio(900.0, 0.85),
    );
    // Two halves that lean against each other.
    let half = move |side: f32| {
        div().absolute().dyn_style(move |s| {
            let (lit, bent) = (lit.get().max(0.0), bent.get().max(0.0));
            let mix = |a: f32, b: f32, k: f32| a + (b - a) * k;
            let thick = mix(2.5, 4.0, lit);
            let whole = mix(mix(32.0, 46.0, lit), 27.0, bent);
            // They lie over each other where they meet, by as much as they are thick.
            let long = (whole + thick) / 2.0;
            let lean = 30.0 * bent;
            s.w(long)
                .h(thick)
                .rounded(thick / 2.0)
                .left(48.0 - long / 2.0)
                .top(10.0 - thick / 2.0 - bent)
                .translate_x(side * (long - thick) / 2.0 * lean.to_radians().cos())
                .rotate(side * lean)
                .bg(Color::WHITE)
        })
    };
    let (from_up, swipe_up, stage_up) = (from.clone(), swipe.clone(), stage.clone());
    let (from_move, swipe_move) = (from.clone(), swipe.clone());
    div()
        .absolute()
        .bottom(0.0_f32)
        .left(0.0_f32)
        .w_full()
        .flex()
        .justify_center()
        .pointer_events_none()
        .child(
            div()
                .relative()
                .w(96.0_f32)
                .h(20.0_f32)
                .pointer_events_auto()
                .cursor(CursorIcon::Pointer)
                .on_hover(move |h| hovered.set(h))
                .on_pointer_down(move |e| {
                    if e.button == Some(PointerButton::Primary) {
                        from.set(Some((e.position.x as f32, e.position.y as f32)));
                        d.arrow.set(true);
                        *swipe.borrow_mut() = Swipe::default();
                    }
                })
                .on_pointer_move(move |e| {
                    let Some((x, y)) = from_move.get() else {
                        return;
                    };
                    let now = (e.position.x as f32, e.position.y as f32);
                    from_move.set(Some(now));
                    let (home, _) = ways(stage.at, (now.0 - x) / scale, (now.1 - y) / scale);
                    let far = swipe_move.borrow_mut().moved(home, 0.0, Instant::now());
                    if let Some((way, far)) = far {
                        stage.hold(&d, way, far);
                    }
                })
                .on_pointer_up(move |_| {
                    if from_up.take().is_none() {
                        return;
                    }
                    let sw = swipe_up.borrow();
                    let pulled = sw.way.map(|w| (w, sw.far(w), sw.speed(Instant::now())));
                    drop(sw);
                    match pulled {
                        Some((way, far, speed)) => stage_up.let_go(&d, way, far, speed),
                        None => panels::close(),
                    }
                })
                // Faint as a whole, as the halves lie over each other in the middle.
                .child(
                    div()
                        .absolute()
                        .inset(0.0)
                        .child(half(-1.0))
                        .child(half(1.0))
                        .dyn_style(move |s| s.opacity(0.36 + 0.58 * lit.get().clamp(0.0, 1.0))),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_keeps_the_way_it_began() {
        let t = Instant::now();
        let mut s = Swipe::default();
        assert_eq!(s.moved(3.0, 1.0, t), None);
        assert_eq!(s.moved(4.0, 1.0, t), Some((Way::Home, 7.0)));
        // However far it goes the other way after that.
        assert_eq!(s.moved(0.0, 90.0, t), Some((Way::Home, 7.0)));
        let mut s = Swipe::default();
        assert_eq!(s.moved(1.0, -9.0, t), Some((Way::Along, -9.0)));
    }

    #[test]
    fn a_third_of_the_way_or_a_flick_is_enough() {
        assert!(goes_on(101.0, 0.0, 300.0) && goes_on(-101.0, 0.0, 300.0));
        assert!(!goes_on(90.0, 100.0, 300.0));
        assert!(goes_on(30.0, 900.0, 300.0) && goes_on(-30.0, -900.0, 300.0));
        // Hardly moved, and far enough but on its way back.
        assert!(!goes_on(8.0, 900.0, 300.0) && !goes_on(150.0, -900.0, 300.0));
    }

    #[test]
    fn the_speed_is_of_the_last_moment() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut s = Swipe::default();
        for i in 0..20u64 {
            // Slow, then quick.
            s.moved(if i < 10 { 0.7 } else { 10.0 }, 0.0, at(i * 10));
        }
        let quick = s.speed(at(195));
        assert!((900.0..1100.0).contains(&quick), "{quick}");
        assert_eq!(s.speed(at(400)), 0.0);
    }

    #[test]
    fn the_edge_goes_with_the_fingers() {
        let goal = RectF::new(1000.0, 44.0, WIDTH, 200.0);
        let home = RectF::new(1200.0, 3.0, 60.0, 30.0);
        for by in [0.0, 20.0, 70.0, 140.0] {
            let r = pulled_home(goal, home, by, PanelSide::Below);
            assert!((r.y + r.height - (244.0 - by)).abs() < 0.01);
        }
        // At the end it is the pill.
        let r = pulled_home(goal, home, 500.0, PanelSide::Below);
        assert!((r.x - home.x).abs() + (r.y - home.y).abs() + (r.width - 60.0).abs() < 0.01);
        assert!((r.height - 30.0).abs() < 0.01);
        // The other way it holds against it.
        let r = pulled_home(goal, home, -50.0, PanelSide::Below);
        assert!(r.height > 200.0 && r.height < 225.0);
        let left = RectF::new(3.0, 500.0, 40.0, 60.0);
        let r = pulled_home(RectF::new(60.0, 400.0, WIDTH, 200.0), left, 50.0, PanelSide::Left);
        assert!((r.x + r.width - (60.0 + WIDTH - 50.0)).abs() < 0.01);
    }

    #[test]
    fn the_shader_compiles() {
        anti_webui::wgpu::check_shader(&LIQUID).unwrap();
    }

    #[test]
    fn a_pill_is_either_away_or_landing_or_shown() {
        let k = key("DP-1", "transfers");
        put(shared().away, &k, true);
        put(shared().away, &k, true);
        assert!(is_away("DP-1", "transfers"));
        assert!(!is_away("DP-2", "transfers") && !is_landing("DP-1", "transfers"));
        put(shared().away, &k, false);
        assert!(!is_away("DP-1", "transfers"));
    }
}
