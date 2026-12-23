// A Pac-Man on his way through an upgrade. Dots run into his mouth all the time; how far he is
// tells how far the upgrade is. Now and then a ghost comes up behind him.
//
// params.at       how far he is, 0 to 1
// params.arrived  how far the packages are downloaded: dots up to there are bright
// params.chew     grows by 1 with each dot he eats
// params.finish   0 to 1 as he goes for the big dot at the end
// params.small    1 in the bar, where there is only room for him
// params.lunge    how many pixels he is away from his place, to go after a ghost
// params.face     1 looking ahead, -1 looking back
// params.ghost    x from his place in pixels, how much of it is there, how scared it is, time
// params.robe     the color of the ghost

const PI: f32 = 3.14159265;

fn over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn ghost(p: vec2<f32>, r: f32, px: f32, look: f32) -> vec4<f32> {
    let scared = params.ghost.z;
    let time = params.ghost.w;
    // A dome on a robe with a wavy hem.
    let hem = r * (0.86 + 0.14 * sin(p.x / r * PI * 3.0 + time * 9.0));
    let dome = length(vec2<f32>(p.x, min(p.y, 0.0))) - r;
    let body = aw_coverage(max(dome, p.y - hem), px);
    let robe = mix(params.robe.rgb, vec3<f32>(0.16, 0.24, 0.95), scared);
    var c = vec4<f32>(robe, 1.0) * body;
    for (var i = -1.0; i < 2.0; i += 2.0) {
        let eye = p - vec2<f32>(i * r * 0.40 + look * r * 0.12, -r * 0.18);
        let white = aw_coverage(length(eye * vec2<f32>(1.0, 0.8)) - r * 0.27, px) * (1.0 - scared);
        c = over(vec4<f32>(white), c);
        let pupil = aw_coverage(length(eye - vec2<f32>(look * r * 0.11, 0.0)) - r * 0.14, px);
        c = over(vec4<f32>(mix(vec3<f32>(0.10, 0.12, 0.45), vec3<f32>(1.0, 0.86, 0.76), scared), 1.0) * pupil, c);
    }
    return c;
}

fn paint(f: Frag) -> vec4<f32> {
    let s = aw_box.scale;
    let size = vec2<f32>(aw_box.size);
    let mid = size.y * 0.5;
    let radius = select(9.0 * s, size.y * 0.5 - 0.5 * s, params.small > 0.5);
    var color = vec4<f32>(0.0);
    var at = vec2<f32>(radius + 1.0 * s, mid);

    if (params.small < 0.5) {
        let first = at.x;
        let last = size.x - 7.0 * s;
        let place = mix(mix(first, last - 20.0 * s, params.at), last, params.finish);
        at.x = place + params.lunge * s;

        let gap = 12.0 * s;
        // From his mouth on, each one gap nearer with every bite.
        let mouth = place + 3.0 * s;
        let k = (f.px.x - mouth) / gap + fract(params.chew);
        let i = max(round(k), 1.0);
        let x = mouth + (i - fract(params.chew)) * gap;
        let born = 1.0 - smoothstep(last - 22.0 * s, last - 13.0 * s, x);
        let bright = 1.0 - smoothstep(-0.5 * gap, 0.5 * gap, x - mix(first, last, params.arrived));
        let dot = aw_coverage(distance(f.px, vec2<f32>(x, mid)) - mix(1.4, 2.2, bright) * s, f.pixel);
        color = mix(params.faint, vec4<f32>(0.92), bright) * (dot * born * (1.0 - params.finish));

        let big = aw_coverage(distance(f.px, vec2<f32>(last, mid)) - 5.0 * s, f.pixel);
        let there = 1.0 - smoothstep(0.55, 0.8, params.finish);
        color = over(params.accent * (big * there * mix(0.4, 1.0, step(0.001, params.finish))), color);

        if (params.ghost.y > 0.0) {
            let g = f.px - vec2<f32>(place + params.ghost.x * s, mid - 0.5 * s);
            color = over(ghost(g, 8.0 * s, f.pixel, mix(1.0, -1.0, params.ghost.z)) * params.ghost.y, color);
        }
    }

    var to = f.px - at;
    // Turning round, he gets thin for a moment.
    let turn = select(-1.0, 1.0, params.face >= 0.0) * max(abs(params.face), 0.3);
    to.x /= turn;
    let body = aw_coverage((length(to) - radius) * abs(turn), f.pixel);
    let half_open = mix(0.05, 0.74, abs(sin(params.chew * PI))) * (1.0 - smoothstep(0.8, 1.0, params.finish));
    // The distance to the two edges of the mouth.
    let lip = vec2<f32>(cos(half_open), sin(half_open));
    let from_lip = lip.x * abs(to.y) - lip.y * (to.x + radius * 0.12);
    let closed = clamp(0.5 + from_lip / f.pixel, 0.0, 1.0);
    return over(params.accent * (body * closed), color);
}
