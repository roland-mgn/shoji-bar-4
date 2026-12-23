// Veils: light that hangs behind the glass like the northern lights far out of focus. There are no
// single lights in it: the same slow hills that shape it also bend it.

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let wide = size.x / size.y;
    let p = f.px / size.y;
    let t = params.time / params.life;
    let h = heard(f.px);
    let all = together(h);
    let q = p * (0.35 + 0.13 * params.lights) / (params.size * 1.45);
    let bent = vec2<f32>(
        hills(q * 0.8 + vec2<f32>(t * 1.0, -t * 0.7), 1.0),
        hills(q * 0.8 + vec2<f32>(-t * 0.8, t * 0.9), 2.0)) - 0.5;
    let at = q + bent * (0.8 + params.uneven * 14.0) + vec2<f32>(t * params.drift * 0.7, 0.0);
    let long = vec2<f32>(1.0 / (1.0 + params.stretch), 1.0);
    // Where there is light: two layers that pass each other.
    let one = hills(at * long + vec2<f32>(0.0, t * 1.1), 3.0);
    let two = hills(at * long * 1.35 + vec2<f32>(t * 0.9, -t * 0.8) + bent.yx, 4.0);
    let edge = 0.18 + 0.4 * params.soft;
    let more = params.grow * (all - 0.3);
    let la = smoothstep(0.5 - edge, 0.5 + edge, one + more);
    let lb = smoothstep(0.5 - edge, 0.5 + edge, two + more);
    let ba = mix(all, h.x, params.own);
    let bb = mix(all, mix(h.y, h.z, 0.5), params.own);
    let wa = la * (params.bright + params.pulse * ba);
    let wb = lb * (params.bright + params.pulse * bb);
    // Which color is where moves even slower.
    let ca = smoothstep(0.08, 0.92, hills(q * 0.55 + bent * 0.5 + vec2<f32>(-t * 0.5, t * 0.3), 5.0));
    let cb = smoothstep(0.08, 0.92, hills(q * 0.55 - bent * 0.5 + vec2<f32>(t * 0.4, t * 0.5), 6.0));
    let w4 = vec4<f32>(wa * (1.0 - ca), wa * ca, wb * (1.0 - cb), wb * cb);
    return shine(f, blended(w4 + 1e-5), (wa + wb) * 1.15, (la * above(ba) + lb * above(bb)) * 1.15);
}
