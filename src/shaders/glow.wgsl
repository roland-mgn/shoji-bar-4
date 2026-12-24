// A still, faint light in an AI's glass, in up to four colors.
//
// params.at        where it is brightest
// params.reach     how far it goes, sideways and down
// params.across    over how many pixels sideways its colors follow each other, or 0 for around it

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn paint(f: Frag) -> vec4<f32> {
    let p = f.px / aw_box.scale;
    let q = p - params.at;
    let d = length(q / params.reach);
    var turn = clamp(atan2(q.y, max(q.x, 0.01)) / 1.5708, 0.0, 1.0) * 3.0;
    if (params.across > 0.0) {
        turn = clamp(p.x / params.across, 0.0, 1.0) * 3.0;
    }
    let i = i32(min(floor(turn), 2.0));
    let c = mix(params.colors[i].rgb, params.colors[i + 1].rgb, smoothstep(0.0, 1.0, turn - f32(i)));
    let fall = clamp(1.0 - d, 0.0, 1.0);
    let a = params.strength * fall * fall;
    let grain = (hash(f.px) - 0.5) / 255.0 * 1.5 * step(0.004, a);
    return vec4<f32>(clamp(c * a + grain, vec3<f32>(0.0), vec3<f32>(a)), a);
}
