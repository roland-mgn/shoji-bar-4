// Not used by the bar since 23 December 2026 (see light_lamps.wgsl). The player lab still compares with it.
// Lamps behind frosted glass, in the colors of a cover. Each has a heart and a long soft fall with
// no edge. It comes up somewhere, drifts a little, goes out, and comes up again somewhere else.
// The music pulses in them: the bass in most, higher sounds in the others.
//
// params.beat   how strong the four parts of the sound are now, against how they usually are

const LAMPS: i32 = 5;

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let wide = size.x / size.y;
    var p = f.px / size.y;
    // Thick glass is not quite even, so no light behind it looks drawn with a compass.
    p += 0.05 * vec2<f32>(sin(p.y * 3.1 + p.x * 1.3 + 0.7), cos(p.x * 2.7 - p.y * 1.1));

    var color = vec3<f32>(0.0);
    var sum = 0.0;
    for (var i = 0; i < LAMPS; i++) {
        let k = f32(i);
        // Each has a life of its own length, and they don't start together.
        let lives = params.time / (11.0 + 1.7 * k) + k * 0.381;
        let n = floor(lives);
        let age = lives - n;
        let there = smoothstep(0.0, 0.26, age) * (1.0 - smoothstep(0.70, 1.0, age));

        // Each has its own part of the width, for no side to stay dark, and drifts on through its life.
        let born = vec2<f32>(fract(k * 0.4 + 0.1) + 0.28 * (hash(vec2<f32>(n * 2.3, k + 5.9)) - 0.5), hash(vec2<f32>(n + 3.7, k * 7.1)));
        let way = 6.2832 * hash(vec2<f32>(k + 11.3, n * 1.9));
        let drift = vec2<f32>(cos(way), sin(way) * 0.7) * (age - 0.5) * 0.85;
        let center = vec2<f32>(wide * born.x, 0.08 + 0.84 * born.y) + drift;

        let band = select(select(0, 1, i == 1), 2, i == 3);
        let beat = 0.25 * params.beat[0] + 0.75 * params.beat[band];

        let r = (0.60 + 0.16 * hash(vec2<f32>(k, n))) * (0.97 + 0.10 * beat);
        let d = distance(p, center) / r;
        // Light spreads far, and falls the slower the farther it is.
        let fall = 0.55 * exp(-d * d * 1.5) + 0.45 / ((1.0 + d * d) * (1.0 + d * d));
        let w = fall * there * (0.52 + 0.40 * beat);
        color += params.colors[i % 4].rgb * w;
        sum += w;
    }
    let mixed = color / max(sum, 1e-4);
    // Among other rows, they fade out where theirs ends.
    let edge = select(1.0, smoothstep(0.0, params.fade, min(f.px.y, size.y - f.px.y)), params.fade > 0.0);
    let a = clamp(edge * params.level * (1.0 - exp(-sum * 1.6)), 0.0, 0.92);
    // Against bands in the soft parts.
    let grain = (hash(f.px) - 0.5) / 255.0 * 1.5;
    return vec4<f32>(clamp(mixed * a + grain * step(0.01, a), vec3<f32>(0.0), vec3<f32>(a)), a);
}
