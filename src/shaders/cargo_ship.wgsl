// A white cargo ship that is loaded while cargo builds: a container for every finished crate, and
// a big one at the bow for the program itself, which fills up while it compiles.
//
// params.boxes     8 to a row, from the deck up: kind, how high above its place, how much of it is
//                  there, shade. Kinds: 0 none, 1 expected, 2 reused, 3 compiled, 4 has warnings,
//                  5 failed
// params.compiled, warned, failed   their colors
// params.app       how full the big container is, or -1 without one
// params.app_kind  its kind
// params.ratio     how much of the build is done, for the small ship
// params.time      for the sea
// params.dip       how many pixels the last container has pushed the ship down
// params.sail      0 to 1 as it leaves
// params.sink      0 to 1 as a container falls overboard
// params.splash    1 as that hits the water, back to 0
// params.small     1 in the bar
// params.id        which ship it is
//
// The boxes are read where they lie, in `aw_params`, which starts with what is drawn now. `params`
// is a copy, and picking one of its boxes would copy them all for every pixel of the screen.

const PI: f32 = 3.14159265;
const LENGTH: f32 = 284.0;
const WATER: f32 = 9.0;

var<private> mine: u32;

fn over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn solid(color: vec3<f32>, a: f32) -> vec4<f32> {
    return vec4<f32>(color, 1.0) * a;
}

fn rect(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn block(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    return rect(p - (a + b) * 0.5, (b - a) * 0.5, r);
}

fn turned(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(c * p.x + s * p.y, c * p.y - s * p.x);
}

fn color_of(kind: f32) -> vec3<f32> {
    if (kind > 4.5) { return params.failed.rgb; }
    if (kind > 3.5) { return params.warned.rgb; }
    if (kind > 2.5) { return params.compiled.rgb; }
    return vec3<f32>(0.46, 0.49, 0.54);
}

// `p` from its middle.
fn container(p: vec2<f32>, half: vec2<f32>, color: vec3<f32>, px: f32) -> vec4<f32> {
    let ribs = 0.94 + 0.06 * sin(p.x * 2.0 * PI / 3.4);
    let light = 1.06 - 0.20 * smoothstep(-half.y, half.y, p.y);
    return solid(min(color * ribs * light, vec3<f32>(1.0)), aw_coverage(rect(p, half, 1.3), px));
}

fn wave(x: f32, front: f32) -> f32 {
    let t = params.time;
    if (front > 0.5) {
        return 1.6 * sin(x * 0.038 - t * 0.80 + 1.0) + 0.8 * sin(x * 0.090 + t * 0.50);
    }
    return 1.4 * sin(x * 0.045 + t * 0.62) + 0.7 * sin(x * 0.083 - t * 0.43) - 2.4;
}

fn sea(y: f32, depth: f32, strength: f32, px: f32) -> vec4<f32> {
    let under = clamp(y / px + 0.5, 0.0, 1.0);
    let body = under * strength * (1.0 - 0.85 * smoothstep(0.0, depth, y));
    let crest = (1.0 - smoothstep(0.0, 1.5, abs(y - 0.4))) * strength * 1.5;
    return solid(vec3<f32>(0.62, 0.80, 1.0), min(body + crest, 1.0));
}

// The ship from the stern at the deck, x to the bow and y down, with what is on it.
fn ship(q: vec2<f32>, px: f32) -> vec4<f32> {
    var c = vec4<f32>(0.0);
    let col = floor((q.x - 38.0) / 24.0);
    if (col >= 0.0 && col < 8.0) {
        for (var row = 0; row < 3; row++) {
            let b = aw_params[mine].boxes[row * 8 + i32(col)];
            if (b.x < 0.5) { continue; }
            let p = q - vec2<f32>(38.0 + col * 24.0 + 12.0, -5.2 - f32(row) * 11.0 - b.y);
            let half = vec2<f32>(11.0, 4.8);
            if (b.x < 1.5) {
                c = over(vec4<f32>(0.10) * aw_coverage(rect(p, half, 1.3), px), c);
            } else {
                c = over(container(p, half, color_of(b.x) * b.w, px) * b.z, c);
            }
        }
    }
    if (params.app >= 0.0) {
        let half = vec2<f32>(20.0, 10.3);
        let p = q - vec2<f32>(253.0, -10.7);
        let d = rect(p, half, 1.8);
        c = over(vec4<f32>(0.10) * aw_coverage(d, px), c);
        c = over(vec4<f32>(0.34) * aw_coverage(abs(d + 0.5) - 0.5, px), c);
        let full = clamp((params.app * 2.0 * half.x - half.x - p.x) / px + 0.5, 0.0, 1.0);
        c = over(container(p, half, color_of(params.app_kind), px) * full, c);
    }

    let white = vec3<f32>(0.95, 0.96, 0.98);
    // The bridge, with its windows, and the funnel.
    let funnel = block(q, vec2<f32>(9.0, -36.0), vec2<f32>(15.0, -26.0), 1.0);
    c = over(solid(mix(params.compiled.rgb, white, step(-32.5, q.y)), aw_coverage(funnel, px)), c);
    let tower = block(q, vec2<f32>(7.0, -29.0), vec2<f32>(28.0, 2.0), 2.0);
    let base = block(q, vec2<f32>(4.0, -11.0), vec2<f32>(33.0, 2.0), 1.6);
    c = over(solid(white * 0.93, aw_coverage(min(tower, base), px)), c);
    let glass = block(q, vec2<f32>(16.0, -26.0), vec2<f32>(28.6, -21.5), 1.0);
    c = over(solid(vec3<f32>(0.13, 0.17, 0.24), aw_coverage(glass, px)), c);
    let port = vec2<f32>(q.x - 12.0 - 6.0 * clamp(round((q.x - 12.0) / 6.0), 0.0, 2.0), q.y + 15.5);
    c = over(solid(vec3<f32>(0.13, 0.17, 0.24), aw_coverage(length(port) - 1.2, px)), c);

    // The hull, higher at the bow.
    let deck = -5.0 * smoothstep(262.0, LENGTH, q.x);
    let stern = (1.0 + q.y * 0.30 - q.x) / 1.04;
    let bow = (q.x - LENGTH + (q.y + 5.0) * 1.05) / 1.45;
    let hull = max(max(deck - q.y, q.y - 18.0), max(stern, bow));
    let stripe = smoothstep(3.4, 3.4 + px, q.y) - smoothstep(5.0, 5.0 + px, q.y);
    let paint_ = mix(white, params.compiled.rgb, stripe * 0.9);
    return over(solid(paint_ * (1.0 - 0.10 * smoothstep(0.0, 12.0, q.y)), aw_coverage(hull, px)), c);
}

fn small_ship(p: vec2<f32>, size: vec2<f32>, px: f32) -> vec4<f32> {
    let bob = 0.45 * sin(params.time * 1.5);
    let q = turned(p - vec2<f32>(size.x * 0.5, 11.0 + bob), 0.035 * sin(params.time * 1.1 + 1.0))
        + vec2<f32>(12.0, 11.0);
    let white = vec3<f32>(0.95, 0.96, 0.98);
    let at = vec2<f32>((q.x - 7.6) / 4.6, (9.6 - q.y) / 3.6);
    let cell = floor(at);
    var c = vec4<f32>(0.0);
    if (cell.x >= 0.0 && cell.x < 3.0 && cell.y >= 0.0 && cell.y < 2.0) {
        let i = cell.y * 3.0 + cell.x;
        let mid = vec2<f32>(7.6 + cell.x * 4.6 + 2.1, 9.6 - cell.y * 3.6 - 1.65);
        let a = aw_coverage(rect(q - mid, vec2<f32>(2.05, 1.55), 0.6), px);
        let there = smoothstep(0.0, 1.0, params.ratio * 6.0 - i);
        let failed = params.sink > 0.0 && i > 4.5;
        c = vec4<f32>(0.22) * a * (1.0 - there);
        c = over(solid(params.compiled.rgb, a * there), c);
        if (failed) { c = solid(params.failed.rgb, a); }
    }
    let tower = block(q, vec2<f32>(2.4, 3.4), vec2<f32>(6.4, 11.0), 0.8);
    c = over(solid(white, aw_coverage(tower, px)), c);
    let stern = 0.8 + (q.y - 9.8) * 0.35 - q.x;
    let bow = (q.x - 23.6 + (q.y - 9.8) * 0.9) / 1.35;
    let hull = max(max(9.8 - q.y, q.y - 14.2), max(stern, bow));
    c = over(solid(white, aw_coverage(hull, px)), c);
    let y = p.y - 13.7 - 0.5 * sin(p.x * 0.75 - params.time * 1.6);
    c = c * (1.0 - 0.8 * smoothstep(0.0, 1.2, y));
    let line = 1.0 - smoothstep(0.35, 1.0, abs(y));
    let ends = smoothstep(0.0, 3.0, p.x) * smoothstep(0.0, 3.0, size.x - p.x);
    return over(solid(vec3<f32>(0.62, 0.80, 1.0), line * 0.75 * ends), c);
}

fn paint(f: Frag) -> vec4<f32> {
    let s = aw_box.scale;
    let size = vec2<f32>(aw_box.size) / s;
    let p = f.px / s;
    let px = f.pixel / s;
    if (params.small > 0.5) {
        // Drawn 17 high, and shown as large as its box is.
        let k = size.y / 17.0;
        return small_ship(p / k, size / k, px / k);
    }

    let t = params.time;
    let deck = size.y - 20.0;
    // Off it goes, slowly at first, and a little aside for what fell in the water.
    let gone = params.sail * params.sail * (size.x * 0.5 + LENGTH * 0.5 + 30.0);
    let left = (size.x - LENGTH) * 0.5 - 4.0 - 16.0 * params.sink + gone;
    let bob = 1.1 * sin(t * 0.9) + params.dip;
    let tilt = 0.007 * sin(t * 0.7 + 1.0) - 0.012 * params.sail * (1.0 - params.sail) * 4.0;
    let pivot = vec2<f32>(LENGTH * 0.5, WATER);
    let q = turned(p - vec2<f32>(left, deck + bob) - pivot, tilt) + pivot;

    let ends = smoothstep(0.0, 30.0, p.x) * smoothstep(0.0, 30.0, size.x - p.x);
    var c = sea(p.y - deck - WATER - wave(p.x, 0.0), 14.0, 0.20, px) * ends;

    let fell = vec2<f32>(left + 311.0, deck + WATER);
    let ring = p.x - fell.x;
    let front = p.y - deck - WATER - wave(p.x, 1.0)
        - params.splash * 4.5 * exp(-ring * ring / 420.0) * cos(ring * 0.30 - params.splash * 9.0);

    var things = vec4<f32>(0.0);
    if (q.x > -8.0 && q.x < LENGTH + 8.0) {
        while (mine < 7u && aw_params[mine].id != params.id) {
            mine += 1u;
        }
        things = ship(q, px);
    }
    // It leaves into the haze.
    things = things * mix(1.0, 1.0 - smoothstep(size.x - 70.0, size.x - 6.0, p.x), step(0.001, params.sail));
    if (params.sink > 0.0) {
        let k = params.sink;
        let from_ = vec2<f32>(left + 262.0, deck - 12.0);
        let at = vec2<f32>(
            mix(from_.x, fell.x, k),
            mix(from_.y, fell.y + 0.8 * sin(t * 1.1), k * k) - 15.0 * sin(PI * k) * (1.0 - k),
        );
        let turn = mix(0.0, 0.24, k) + 1.5 * sin(PI * k) + 0.05 * sin(t * 0.9) * k;
        things = over(container(turned(p - at, turn), vec2<f32>(14.0, 6.2), params.failed.rgb, px), things);
    }
    // What is under water is hardly seen.
    things = things * (1.0 - 0.86 * smoothstep(0.0, 5.0, front));
    c = over(things, c);
    return over(sea(front, 11.0, 0.30, px) * ends, c);
}
