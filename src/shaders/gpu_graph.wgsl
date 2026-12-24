// How hard the graphics card worked in the last minute, drawn like the speed of a download: a line up
// to a dot, with light below it. The newest second is at the dot, and the older ones go to the left.
//
// params.slots    one for each second, the newest first: 0 to 1, 2 more if the card was slowed down,
//                 and negative before anything was heard
// params.accent   the color of the line
// params.slowed   its color where the card was slowed down
// params.flow     how far it is to the next second, 0 to 1
// params.room     how much there is of this box after the dot, in logical pixels
// params.id       which graph it is
//
// The seconds are read where they lie, in `aw_params`: `params` is a copy, and picking one of its
// seconds would copy them all for every pixel of the screen.

const SLOTS: i32 = 64;
// The seconds that fit.
const SPAN: f32 = 60.0;

var<private> mine: u32;

fn over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn slot(i: i32) -> f32 {
    let k = clamp(i, 0, SLOTS - 1);
    return aw_params[mine].slots[k / 4][k % 4];
}

fn load(i: i32) -> f32 {
    let v = slot(i);
    return max(select(v, v - 2.0, v >= 2.0), 0.0);
}

// How steep the curve is at b, flat at a peak, so that it doesn't overshoot.
fn slope(a: f32, b: f32, c: f32) -> f32 {
    let l = b - a;
    let r = c - b;
    if (l * r <= 0.0) {
        return 0.0;
    }
    return 2.0 * l * r / (l + r);
}

// The load so many seconds ago, on a curve that never goes past the points.
fn load_at(ago: f32) -> f32 {
    let i = i32(floor(ago));
    let t = ago - floor(ago);
    let a = load(i);
    let b = load(i + 1);
    let s0 = slope(load(i - 1), a, b);
    let s1 = slope(a, b, load(i + 2));
    let u = 1.0 - t;
    return a * u * u * (1.0 + 2.0 * t) + s0 * t * u * u + b * t * t * (3.0 - 2.0 * t) - s1 * t * t * u;
}

fn paint(f: Frag) -> vec4<f32> {
    let s = aw_box.scale;
    mine = select(1u, 0u, aw_params[0].id == params.id);
    let size = vec2<f32>(aw_box.size);
    // The dot and its light have room at the end.
    let end = size.x - params.room * s;
    let second = end / SPAN;
    let top = 5.0 * s;
    let foot = size.y - 17.0 * s;
    let tall = foot - top;
    let p = f.px;
    let newest = 1.0 - params.flow;
    let ago = max((end - p.x) / second, 0.0) + newest;

    // The line around here, as short straight pieces: near a peak it is much steeper than wide.
    var away = 1e6;
    var here = 0.0;
    var last = vec2<f32>(0.0);
    for (var i = -3; i <= 3; i++) {
        let x = min(p.x + f32(i) * s, end);
        let at = vec2<f32>(x, foot - tall * load_at((end - x) / second + newest));
        if (i > -3) {
            let d = at - last;
            let t = clamp(dot(p - last, d) / max(dot(d, d), 1e-4), 0.0, 1.0);
            away = min(away, distance(p, last + d * t));
        }
        if (i == 0) {
            here = at.y;
        }
        last = at;
    }
    // Its light, also from beside what is right above: it would end in a straight edge under each
    // steep part.
    var lit = 0.0;
    var all = 0.0;
    for (var j = -4; j <= 4; j++) {
        let w = exp(-f32(j * j) / 7.0);
        let x = min(p.x + f32(j) * 4.2 * s, end);
        let below = p.y - foot + tall * load_at((end - x) / second + newest);
        lit += w * exp(-max(below, 0.0) / (8.5 * s)) * smoothstep(-3.0 * s, 3.0 * s, below);
        all += w;
    }

    let i = i32(floor(ago));
    let t = ago - floor(ago);
    let known = mix(step(0.0, slot(i)), step(0.0, slot(i + 1)), t);
    let hot = mix(step(2.0, slot(i)), step(2.0, slot(i + 1)), t);
    let color = mix(params.accent, params.slowed, hot);
    let begins = smoothstep(0.0, 34.0 * s, p.x);
    let ends = 1.0 - smoothstep(end - 14.0 * s, end + 3.0 * s, p.x);
    let room = 1.0 - smoothstep(size.y - 13.0 * s, size.y - 1.0 * s, p.y);

    let tip = vec2<f32>(end, foot - tall * load_at(newest));
    let glow = lit / all * step(here, p.y) * 0.36 * known * begins * ends;
    let around = exp(-distance(p, tip) / (5.5 * s)) * 0.38 * (1.0 - smoothstep(size.x - 6.0 * s, size.x, p.x)) * smoothstep(0.0, 5.0 * s, p.y);
    var out = color * (max(glow, around) * room);
    let line = aw_coverage(away - 0.9 * s, f.pixel) * begins * step(p.x, end);
    out = over(mix(params.faint, color, known) * line, out);
    let dot_ = aw_coverage(distance(p, tip) - 2.8 * s, f.pixel);
    return over(vec4<f32>(dot_), out);
}
