// Water light: what the sun does on the bottom of a pool, seen through frosted glass.

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let p = f.px / size.y;
    let t = params.time / params.life * 5.0;
    let h = heard(f.px);
    let all = together(h);
    let q = p * (1.1 + 0.28 * params.lights) / (params.size * 1.5);
    var i = q + params.uneven * 4.0 * vec2<f32>(sin(q.y * 1.3), cos(q.x * 1.1));
    var c = 0.0;
    for (var n = 0; n < 3; n++) {
        let k = f32(n);
        let u = t * (1.0 - 0.27 * k) * (0.4 + params.drift);
        i = q + vec2<f32>(cos(u - i.x) + sin(u * 0.8 + i.y), sin(u * 0.9 - i.y) + cos(u + i.x)) * (0.55 + 0.3 * params.stretch);
        c += 0.5 + 0.5 * sin(i.x * 1.3 + i.y * 1.1 + k * 2.1);
    }
    c /= 3.0;
    let sharp = 1.2 + 3.4 * (1.0 - params.soft);
    // Rounded at the top, or the middle of each line would be drawn as with a pencil.
    let off = sqrt((c - 0.5) * (c - 0.5) + 0.04 * params.soft * params.soft);
    let net = pow(clamp(1.0 - off * 1.7, 0.0, 1.0), sharp) * (1.0 + params.grow * (all - 0.3));
    let ca = smoothstep(0.15, 0.85, hills(q * 0.35 + vec2<f32>(t * 0.05, 0.0), 1.0));
    let cb = smoothstep(0.15, 0.85, hills(q * 0.35 - vec2<f32>(0.0, t * 0.04), 2.0));
    let beat = mix(all, mix(h.x, h.z, cb), params.own);
    let w = net * (params.bright + params.pulse * beat) * 1.2;
    return shine(f, blended(vec4<f32>((1.0 - ca) * (1.0 - cb), ca * (1.0 - cb), (1.0 - ca) * cb, ca * cb)), w, net * above(beat) * 1.2);
}
