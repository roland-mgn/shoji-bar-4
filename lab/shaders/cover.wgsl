// Cover light: the cover itself, so soft that only its colors are left, behind the glass. Three
// copies of it turn at different speeds, as in Apple Music, and light wanders over them.

// How much a color of the 5 x 5 counts at this distance from it. The curve has no corner.
fn near(d: f32) -> f32 {
    let x = abs(d);
    let y = max(2.0 - x, 0.0);
    return select(y * y * y / 6.0, 2.0 / 3.0 - x * x + 0.5 * x * x * x, x < 1.0);
}

fn row(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32>, e: vec4<f32>, x: vec4<f32>, last: f32) -> vec3<f32> {
    return a.rgb * x.x + b.rgb * x.y + c.rgb * x.z + d.rgb * x.w + e.rgb * last;
}

// The cover at a place, 0 to 1 over its width and mirrored past that. Smooth without any blur.
fn cover_at(uv: vec2<f32>) -> vec3<f32> {
    let m = 1.0 - abs(fract(uv * 0.5) * 2.0 - 1.0);
    let g = m * 4.0;
    // Past the edge the outer colors go on.
    let x = vec4<f32>(near(g.x) + near(g.x + 1.0), near(g.x - 1.0), near(g.x - 2.0), near(g.x - 3.0));
    let xe = near(g.x - 4.0) + near(g.x - 5.0);
    return row(params.cover[0], params.cover[1], params.cover[2], params.cover[3], params.cover[4], x, xe) * (near(g.y) + near(g.y + 1.0))
        + row(params.cover[5], params.cover[6], params.cover[7], params.cover[8], params.cover[9], x, xe) * near(g.y - 1.0)
        + row(params.cover[10], params.cover[11], params.cover[12], params.cover[13], params.cover[14], x, xe) * near(g.y - 2.0)
        + row(params.cover[15], params.cover[16], params.cover[17], params.cover[18], params.cover[19], x, xe) * near(g.y - 3.0)
        + row(params.cover[20], params.cover[21], params.cover[22], params.cover[23], params.cover[24], x, xe) * (near(g.y - 4.0) + near(g.y - 5.0));
}

fn turned(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    var p = f.px / size.y - vec2<f32>(0.5 * size.x / size.y, 0.5);
    let t = params.time / params.life;
    let h = heard(f.px);
    let all = together(h);
    let bent = vec2<f32>(hills(p * 0.9 + vec2<f32>(t * 0.9, -t * 0.5), 1.0), hills(p * 0.9 + vec2<f32>(-t * 0.6, t * 0.8), 2.0)) - 0.5;
    p += bent * (params.uneven * 8.0 + params.stretch * 0.5);
    let zoom = params.size * 1.6 * (1.0 + params.grow * (all - 0.3));

    // The three copies, each a little elsewhere.
    let a = cover_at(turned(p / zoom, t * 1.05) * 0.5 + vec2<f32>(0.5, 0.5));
    let b = cover_at(turned(p / (zoom * 0.8) + vec2<f32>(0.5, -0.3) * params.drift, -t * 1.4 + 2.0) * 0.5 + 0.5);
    let c = cover_at(turned(p / (zoom * 1.3) + vec2<f32>(-0.6, 0.4) * params.drift, t * 1.8 + 4.0) * 0.5 + 0.5);
    let q = p * (0.55 + 0.11 * params.lights) / (0.4 + params.size);
    let reach = 0.14 + 0.38 * params.soft;
    let wa = 0.15 + smoothstep(0.5 - reach, 0.5 + reach, hills(q + vec2<f32>(t * 1.1, t * 0.4), 3.0));
    let wb = 0.15 + smoothstep(0.5 - reach, 0.5 + reach, hills(q + vec2<f32>(-t * 0.8, t * 0.7), 4.0));
    let wc = 0.15 + smoothstep(0.5 - reach, 0.5 + reach, hills(q + vec2<f32>(t * 0.5, -t * 1.0), 5.0));
    // Each copy pulses with its own part of the sound.
    let ba = mix(all, h.x, params.own);
    let bb = mix(all, h.y, params.own);
    let bc = mix(all, h.z, params.own);
    let la = wa * (params.bright + params.pulse * ba);
    let lb = wb * (params.bright + params.pulse * bb);
    let lc = wc * (params.bright + params.pulse * bc);
    let sum = la + lb + lc;
    var color = (a * la + b * lb + c * lc) / max(sum, 1e-4);
    if (params.blend > 0.0) {
        let lab = (to_lab(a) * la + to_lab(b) * lb + to_lab(c) * lc) / max(sum, 1e-4);
        color = mix(color, from_lab(lab), params.blend);
    }
    let more = (wa * above(ba) + wb * above(bb) + wc * above(bc)) * 0.75;
    return shine(f, color, mix(sum * 0.75, sum * sum * 0.75, 1.0 - params.soft), more);
}
