// The glass of the islands: up to three rounded shapes that stick together where they meet, as
// drops do, with one rim around all of it and one shadow under it.
//
// params.rects[i]  x, y, width, height in logical pixels from the corner of this box
// params.looks[i]  corner radius, how opaque it is, how much of the pill's black it still has, unused
// params.stick     over how many logical pixels they reach for each other

fn over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn paint(f: Frag) -> vec4<f32> {
    let s = aw_box.scale;
    let p = f.px;
    let k = params.stick * s;
    var d = 1e6;
    var weight = 0.0;
    var alpha = 0.0;
    var black = 0.0;
    for (var i = 0; i < 3; i++) {
        let look = params.looks[i];
        let r = params.rects[i] * s;
        if (look.y <= 0.0 || r.z <= 0.0) {
            continue;
        }
        let e = aw_rounded_box_distance(p, r, vec4<f32>(min(look.x * s, min(r.z, r.w) * 0.5)));
        if (k > 0.01 && d < 1e5) {
            let h = max(k - abs(d - e), 0.0) / k;
            d = min(d, e) - h * h * k * 0.25;
        } else {
            d = min(d, e);
        }
        // How it looks somewhere is how the shapes near there do.
        let w = exp(-max(e, 0.0) / (6.0 * s)) + 1e-5;
        weight += w;
        alpha += look.y * w;
        black += look.z * w;
    }
    if (weight <= 0.0 || d > 30.0 * s) {
        return vec4<f32>(0.0);
    }
    alpha /= weight;
    black /= weight;

    let inside = aw_coverage(d, f.pixel);
    // Below it, and only outside of it: under the glass it would show through.
    let fall = clamp(1.0 - max(d - 1.0 * s, 0.0) / (26.0 * s), 0.0, 1.0);
    let shade = params.shadow * fall * fall * (1.0 - inside) * alpha;
    var color = vec4<f32>(0.0, 0.0, 0.0, shade);

    let fill_a = mix(params.glass_alpha, 1.0, black) * alpha;
    color = over(vec4<f32>(params.glass.rgb * fill_a, fill_a) * inside, color);

    // Light from above: a line along the rim, and a breath of it inside.
    let up = clamp(1.0 - p.y / f32(aw_box.size.y), 0.0, 1.0);
    let rim = aw_coverage(abs(d + 0.6 * s) - 0.5 * s, f.pixel) * mix(0.13, 0.26, up);
    let sheen = exp(d / (7.0 * s)) * 0.05 * (1.0 - black);
    return over(vec4<f32>((rim + sheen) * alpha * inside), color);
}
