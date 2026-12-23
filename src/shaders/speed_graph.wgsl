// How fast a download has been, over the part of the file that is done. Each part keeps its place
// and its value for good, so the curve only ever grows at its end.
//
// params.slots    the speed of each 64th of the file, negative where it is not known
// params.progress how far the file is, 0 to 1
// params.tip      the speed there
// params.scale    the speed that is as high as the graph gets
// params.sweep    0 to 1 for a file of unknown size, otherwise negative

const SLOTS: f32 = 64.0;

fn over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn slot(i: i32) -> f32 {
    let k = clamp(i, 0, 63);
    return params.slots[k / 4][k % 4];
}

// The number of the slots that are done.
fn done() -> i32 {
    return i32(floor(clamp(params.progress, 0.0, 1.0) * SLOTS));
}

// The speed at point i of the curve: the middles of the slots that are done, then the tip.
fn point(i: i32, n: i32) -> f32 {
    if (i >= n) {
        return params.tip;
    }
    let v = slot(i);
    if (v < 0.0) {
        // Before what is known, as it was at the start of that.
        for (var k = max(i, 0) + 1; k < n; k++) {
            if (slot(k) >= 0.0) {
                return slot(k);
            }
        }
        return params.tip;
    }
    return v;
}

fn at_point(i: i32, n: i32) -> f32 {
    if (i < 0) {
        return 0.0;
    }
    if (i >= n) {
        return clamp(params.progress, 0.0, 1.0);
    }
    return (f32(i) + 0.5) / SLOTS;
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

// A curve through the points that never goes past them.
fn speed_at(x: f32) -> f32 {
    let n = done();
    var i = i32(floor(x * SLOTS - 0.5));
    i = clamp(i, -1, n - 1);
    let x0 = at_point(i, n);
    let x1 = at_point(i + 1, n);
    let t = clamp((x - x0) / max(x1 - x0, 1e-5), 0.0, 1.0);
    let a = point(max(i, 0), n);
    let b = point(i + 1, n);
    let s0 = slope(point(max(i - 1, 0), n), a, b);
    let s1 = slope(a, b, point(i + 2, n));
    let u = 1.0 - t;
    return a * u * u * (1.0 + 2.0 * t) + s0 * t * u * u + b * t * t * (3.0 - 2.0 * t) - s1 * t * t * u;
}

fn paint(f: Frag) -> vec4<f32> {
    let s = aw_box.scale;
    let size = vec2<f32>(aw_box.size);
    let pad = 4.0 * s;
    let left = pad;
    let width = size.x - 2.0 * pad;
    let base = size.y - 11.0 * s;
    let x = (f.px.x - left) / width;
    let ends = smoothstep(-0.004, 0.004, x) * (1.0 - smoothstep(0.996, 1.004, x));
    var color = vec4<f32>(0.0);

    if (params.sweep >= 0.0) {
        let line = aw_coverage(abs(f.px.y - base) - 0.75 * s, f.pixel) * ends;
        let from_head = abs(x - (params.sweep * 1.4 - 0.2));
        let lit = exp(-from_head * from_head * 60.0);
        color = over(params.faint * line, color);
        return over(params.accent * (line * lit), color);
    }

    let progress = clamp(params.progress, 0.0, 1.0);
    let top = 5.0 * s;
    let tall = base - top;
    let scale = max(params.scale, 1.0);
    let here = clamp(x, 0.0, progress);
    let y = base - tall * clamp(speed_at(here) / scale, 0.0, 1.0);

    let tip = vec2<f32>(left + progress * width, base - tall * clamp(params.tip / scale, 0.0, 1.0));

    // What is to come: a faint line on from the dot.
    let ahead = aw_coverage(abs(f.px.y - tip.y) - 0.5 * s, f.pixel) * ends;
    color = params.faint * ahead * smoothstep(tip.x + 5.0 * s, tip.x + 12.0 * s, f.px.x);

    // Light under the line, gone before it gets anywhere, so that nothing looks closed in.
    let below = max(f.px.y - y, 0.0) * step(y, f.px.y);
    let sides = smoothstep(0.0, 16.0 * s, f.px.x - left) * smoothstep(0.0, 16.0 * s, tip.x + 5.0 * s - f.px.x);
    let foot = 1.0 - smoothstep(size.y - 14.0 * s, size.y - 1.0 * s, f.px.y);
    let glow = exp(-below / (8.5 * s)) * step(y, f.px.y) * sides * foot * 0.34;
    let around = exp(-distance(f.px, tip) / (5.5 * s)) * foot * 0.38;
    color = over(params.accent * max(glow, around), color);

    let inside = aw_coverage((x - progress) * width, f.pixel) * ends;
    if (inside > 0.0) {
        // The slope, so that the line is as thick where it is steep.
        let dx = 1.0 / width;
        let ahead_y = base - tall * clamp(speed_at(min(here + dx, progress)) / scale, 0.0, 1.0);
        let back_y = base - tall * clamp(speed_at(max(here - dx, 0.0)) / scale, 0.0, 1.0);
        let slope = (ahead_y - back_y) * 0.5;
        let away = abs(f.px.y - y) / sqrt(1.0 + slope * slope);
        let begins = smoothstep(0.0, 10.0 * s, f.px.x - left);
        color = over(params.accent * (aw_coverage(away - 0.9 * s, f.pixel) * inside * begins), color);
    }

    let dot = aw_coverage(distance(f.px, tip) - 2.8 * s, f.pixel);
    return over(vec4<f32>(dot), color);
}
