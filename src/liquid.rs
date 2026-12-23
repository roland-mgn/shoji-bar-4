//! How a pill of the bar becomes an island and goes back, as one drop of glass.
//!
//! The island's layer draws a drop that starts exactly over the pill. Once it is there the pill
//! leaves the bar, and the others close the gap. Closing goes the other way: the pill's place opens
//! again with nothing in it, the drop shrinks into it, and then the pill is shown. While one island
//! takes another's place both drops move at once and stick together where they meet.
//!
//! What a drop looks like on the way comes only from how wide it is, so turning back halfway needs
//! nothing special.

use crate::panels::LiveTarget;
use crate::placement::{BarPlacement, PANEL_EDGE, PanelSide, anchored_start};
use crate::theme::{GLASS, GLASS_ALPHA, GLASS_SHADOW, live_fg};
use crate::ui::apple_fluid;
use anti_webui::core::geometry::{RectF, RectI};
use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
        let h = d.height.get().min(self.tallest).max(30.0);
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
        effect(move || {
            if d.shown.with(Option::is_none) || !d.open.get() || d.height.get() < 4.0 {
                return;
            }
            let goal = stage.goal(&d);
            untrack(|| {
                let settled = d.way() > 0.97;
                d.go(
                    goal,
                    if settled {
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
                .map(|d| {
                    let r = stage.goal(d);
                    RectI::new(
                        r.x.floor() as i32,
                        r.y.floor() as i32,
                        r.width.ceil() as i32,
                        r.height.ceil() as i32,
                    )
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
        let tallest = stage.tallest;
        root = root.child(for_each(
            move || d.shown.get().into_iter().collect::<Vec<_>>(),
            Clone::clone,
            move |shown: Shown| {
                let light = light(&shown.target);
                drop_view(d, tallest, light, body(shown.target), face(shown.pill))
            },
        ));
    }
    root
}

/// What is in a drop, cut to its shape: the island and, near the bar, the pill's own look.
fn drop_view(d: Drop, tallest: f32, light: Option<Div>, body: Div, face: Div) -> Div {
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
            .top(0.0_f32)
            .w(WIDTH)
            .dyn_style(move |s| {
                let c = clear.get();
                let s = s
                    .left((d.right.get() - d.left.get() - WIDTH) / 2.0)
                    .opacity(c);
                let s = if c > 0.98 { s } else { s.blur((1.0 - c) * 7.0) };
                if c > 0.5 { s } else { s.pointer_events_none() }
            })
            .child(
                div().w_full().max_h(tallest).overflow_y_scroll().child(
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

#[cfg(test)]
mod tests {
    use super::*;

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
