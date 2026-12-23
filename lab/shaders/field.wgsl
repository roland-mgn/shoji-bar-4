// Color field: the whole glass glows, and the colors flow into each other around points that
// wander. It is what designers call a mesh gradient. Light and shade pass over it.

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let wide = size.x / size.y;
    var p = f.px / size.y;
    let t = params.time / params.life * 6.2832;
    let h = heard(f.px);
    let all = together(h);
    p += params.uneven * 2.0 * vec2<f32>(sin(p.y * 2.3 + t * 0.31), cos(p.x * 1.9 - t * 0.27));
    p += params.stretch * 0.25 * vec2<f32>(sin(p.y * 3.7 - t * 0.23 + 1.0), sin(p.x * 2.9 + t * 0.19));
    let count = i32(params.lights + 0.5);
    let sharp = 4.4 - 2.6 * params.soft;
    var w4 = vec4<f32>(0.0);
    var sum = 0.0;
    var light = 0.0;
    var more = 0.0;
    for (var i = 0; i < count; i++) {
        let k = f32(i);
        let part = vec2<f32>(fract(k * 0.618 + 0.15), fract(k * 0.414 + 0.3));
        let go = vec2<f32>(sin(t * (0.21 + 0.043 * k) + k * 2.4), cos(t * (0.17 + 0.037 * k) + k * 1.7));
        let center = vec2<f32>(wide * part.x, part.y) + go * vec2<f32>(0.62, 0.42) * params.drift;
        let beat = (1.0 - params.own) * all + params.own * part_of(h, i);
        let r = params.size * (1.0 + params.grow * (beat - 0.3));
        let d = distance(p, center) / r;
        let w = 1.0 / (0.08 + pow(d, sharp));
        // How bright this point is comes and goes.
        let up = 0.5 + 0.5 * sin(t * (0.29 + 0.05 * k) + k * 4.1);
        w4 += in_color(i, w);
        sum += w;
        light += w * (0.35 + 0.65 * up) * (params.bright + params.pulse * beat);
        more += w * (0.35 + 0.65 * up) * above(beat);
    }
    return shine(f, blended(w4), light / max(sum, 1e-4) * 1.25, more / max(sum, 1e-4) * 1.25);
}
