// Lamps: each comes up somewhere, drifts a little, goes out, and comes up again somewhere else.
// With the values of "Now" this is the bar's aura.wgsl.

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let wide = size.x / size.y;
    var p = f.px / size.y;
    // Thick glass is not quite even, so no light behind it looks drawn with a compass.
    p += params.uneven * vec2<f32>(sin(p.y * 3.1 + p.x * 1.3 + 0.7), cos(p.x * 2.7 - p.y * 1.1));

    let h = heard(f.px);
    let all = together(h);
    let count = i32(params.lights + 0.5);
    // More blur: each spreads wider and gets weaker, as a lamp does that stands farther behind the
    // glass. 0.45 is what aura.wgsl has.
    let far = exp2(1.5 * (params.soft - 0.45));
    var w4 = vec4<f32>(0.0);
    var sum = 0.0;
    var more = 0.0;
    for (var i = 0; i < count; i++) {
        let k = f32(i);
        // Each has a life of its own length, and they don't start together.
        let lives = params.time / (params.life + params.life * 0.154545455 * k) + k * 0.381;
        let n = floor(lives);
        let age = lives - n;
        let there = smoothstep(0.0, 0.26, age) * (1.0 - smoothstep(0.70, 1.0, age));

        // Each has its own part of the width, for no side to stay dark, and drifts on through its life.
        let born = vec2<f32>(fract(k * 0.4 + 0.1) + 0.28 * (hash(vec2<f32>(n * 2.3, k + 5.9)) - 0.5), hash(vec2<f32>(n + 3.7, k * 7.1)));
        let way = 6.2832 * hash(vec2<f32>(k + 11.3, n * 1.9));
        let drift = vec2<f32>(cos(way), sin(way) * 0.7) * (age - 0.5) * params.drift;
        let center = vec2<f32>(wide * born.x, 0.08 + 0.84 * born.y) + drift;

        let beat = (1.0 - params.own) * all + params.own * part_of(h, i);

        let r = (params.size + params.vary * hash(vec2<f32>(k, n))) * (0.97 + params.grow * beat);
        var to = p - center;
        if (params.stretch > 0.0) {
            // Longer one way than the other, and turning slowly.
            let turn = 6.2832 * hash(vec2<f32>(n * 3.1, k + 2.7)) + (age - 0.5) * 0.8;
            let along = vec2<f32>(cos(turn), sin(turn));
            let part = dot(to, along);
            to -= along * part * (params.stretch / (1.0 + params.stretch));
        }
        let d = length(to) / (r * far);
        // Light spreads far, and falls the slower the farther it is.
        let fall = (1.0 - params.soft) * exp(-d * d * 1.5) + params.soft / ((1.0 + d * d) * (1.0 + d * d));
        let w = fall * there * (params.bright + params.pulse * beat) / far;
        // With clean mixing the nearest light decides the color more, and fewer places turn gray.
        w4 += in_color(i, w * mix(1.0, w * 3.0, params.blend));
        sum += w;
        more += fall * there * above(beat) / far;
    }
    return shine(f, blended(w4), sum, more);
}
