// What all kinds of light share. The page and the bar both compile exactly this text.
//
// params.colors   the four colors of the cover, dark enough for white text
// params.cover    the cover itself as 5 x 5 colors, treated the same way
// params.past     how strong the four parts of the sound were: now, and every 1/30 s before
// params.share    how much each part of the sound counts for the pulse

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Smooth hills and valleys from 0 to 1, without a grid one could see.
fn hills(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let o = vec2<f32>(seed * 17.3, seed * 9.1);
    let a = hash(i + o);
    let b = hash(i + o + vec2<f32>(1.0, 0.0));
    let c = hash(i + o + vec2<f32>(0.0, 1.0));
    let d = hash(i + o + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// The beat at a place: 0 to 1, about 0.3 at rest. With `travel` it starts at the cover, and is seen
// so many seconds later at the far end.
fn heard(px: vec2<f32>) -> vec4<f32> {
    if (params.travel <= 0.0) {
        return params.past[0];
    }
    let away = distance(px / aw_box.scale, vec2<f32>(48.0, 48.0)) / 344.0;
    // Each entry is named by a constant: looking one up by a computed number makes the chip keep the
    // whole list in memory for every pixel, which is 20 times slower.
    let at = clamp(away * params.travel * 30.0, 0.0, 15.0);
    var sum = vec4<f32>(0.0);
    sum += params.past[0] * max(1.0 - abs(at - 0.0), 0.0);
    sum += params.past[1] * max(1.0 - abs(at - 1.0), 0.0);
    sum += params.past[2] * max(1.0 - abs(at - 2.0), 0.0);
    sum += params.past[3] * max(1.0 - abs(at - 3.0), 0.0);
    sum += params.past[4] * max(1.0 - abs(at - 4.0), 0.0);
    sum += params.past[5] * max(1.0 - abs(at - 5.0), 0.0);
    sum += params.past[6] * max(1.0 - abs(at - 6.0), 0.0);
    sum += params.past[7] * max(1.0 - abs(at - 7.0), 0.0);
    sum += params.past[8] * max(1.0 - abs(at - 8.0), 0.0);
    sum += params.past[9] * max(1.0 - abs(at - 9.0), 0.0);
    sum += params.past[10] * max(1.0 - abs(at - 10.0), 0.0);
    sum += params.past[11] * max(1.0 - abs(at - 11.0), 0.0);
    sum += params.past[12] * max(1.0 - abs(at - 12.0), 0.0);
    sum += params.past[13] * max(1.0 - abs(at - 13.0), 0.0);
    sum += params.past[14] * max(1.0 - abs(at - 14.0), 0.0);
    sum += params.past[15] * max(1.0 - abs(at - 15.0), 0.0);
    return sum;
}

// One of the parts of the sound: the bass for most lights, higher ones for some.
fn part_of(h: vec4<f32>, i: i32) -> f32 {
    return select(select(h.x, h.y, i % 5 == 1), h.z, i % 5 == 3);
}

// `w` in the place of the color a light has.
fn in_color(i: i32, w: f32) -> vec4<f32> {
    let c = i % 4;
    return select(vec4<f32>(0.0), vec4<f32>(w), vec4<bool>(c == 0, c == 1, c == 2, c == 3));
}

// The parts of the sound together.
fn together(h: vec4<f32>) -> f32 {
    return dot(h, params.share) / max(dot(params.share, vec4<f32>(1.0)), 1e-4);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn to_screen(c: vec3<f32>) -> vec3<f32> {
    let v = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308));
}

// OKLab by Björn Ottosson: mixing in it keeps colors clean where they meet.
fn to_lab(c: vec3<f32>) -> vec3<f32> {
    let l = to_linear(c);
    let m = pow(max(vec3<f32>(
        dot(l, vec3<f32>(0.4122214708, 0.5363325363, 0.0514459929)),
        dot(l, vec3<f32>(0.2119034982, 0.6806995451, 0.1073969566)),
        dot(l, vec3<f32>(0.0883024619, 0.2817188376, 0.6299787005))), vec3<f32>(0.0)), vec3<f32>(1.0 / 3.0));
    return vec3<f32>(
        dot(m, vec3<f32>(0.2104542553, 0.7936177850, -0.0040720468)),
        dot(m, vec3<f32>(1.9779984951, -2.4285922050, 0.4505937099)),
        dot(m, vec3<f32>(0.0259040371, 0.7827717662, -0.8086757660)));
}

fn from_lab(c: vec3<f32>) -> vec3<f32> {
    let r = vec3<f32>(
        dot(c, vec3<f32>(1.0, 0.3963377774, 0.2158037573)),
        dot(c, vec3<f32>(1.0, -0.1055613458, -0.0638541728)),
        dot(c, vec3<f32>(1.0, -0.0894841775, -1.2914855480)));
    let m = r * r * r;
    return to_screen(vec3<f32>(
        dot(m, vec3<f32>(4.0767416621, -3.3077115913, 0.2309699292)),
        dot(m, vec3<f32>(-1.2684380046, 2.6097574011, -0.3413193965)),
        dot(m, vec3<f32>(-0.0041960863, -0.7034186147, 1.7076147010))));
}

// The four colors by weight, mixed on the screen's numbers or in OKLab.
fn blended(w: vec4<f32>) -> vec3<f32> {
    let n = w / max(w.x + w.y + w.z + w.w, 1e-4);
    var c = params.colors[0].rgb * n.x + params.colors[1].rgb * n.y + params.colors[2].rgb * n.z + params.colors[3].rgb * n.w;
    if (params.blend > 0.0) {
        let lab = to_lab(params.colors[0].rgb) * n.x + to_lab(params.colors[1].rgb) * n.y
            + to_lab(params.colors[2].rgb) * n.z + to_lab(params.colors[3].rgb) * n.w;
        c = mix(c, from_lab(lab), params.blend);
    }
    return c;
}

// What a beat adds above rest.
fn above(beat: f32) -> f32 {
    return max(beat - 0.3, 0.0);
}

// From an amount of light in a color to what is drawn over the glass. `light` covers what is behind,
// which over a bright wallpaper hardly makes it brighter; `more`, the light of the beat, is added to
// it, as a lamp does it, and is seen over any wallpaper.
fn shine(f: Frag, color: vec3<f32>, light: f32, more: f32) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let gray = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
    var c = clamp(mix(vec3<f32>(gray), color, params.strength), vec3<f32>(0.0), vec3<f32>(1.0));
    if (params.strength > 1.0) {
        // Stronger, but not lighter than it was: white text has to stay readable.
        let y = vec3<f32>(0.2126, 0.7152, 0.0722);
        c *= pow(min(dot(to_linear(color), y) / max(dot(to_linear(c), y), 1e-5), 1.0), 1.0 / 2.4);
    }
    // Among other rows, they fade out where theirs ends.
    let edge = select(1.0, smoothstep(0.0, params.fade, min(f.px.y, size.y - f.px.y)), params.fade > 0.0);
    // Calmer where the title and the times are, with no edge of its own.
    let q = (f.px / aw_box.scale - vec2<f32>(225.0, 62.0)) / vec2<f32>(210.0, 74.0);
    let calm = 1.0 - params.text * exp(-dot(q, q));
    let a = clamp(edge * calm * params.level * (1.0 - exp(-light * params.density)), 0.0, 0.92);
    // Against bands in the soft parts.
    let grain = (hash(f.px) - 0.5) / 255.0 * params.grain;
    let under = clamp(c * a + grain * step(0.01, a), vec3<f32>(0.0), vec3<f32>(a));
    if (params.glow <= 0.0) {
        return vec4<f32>(under, a);
    }
    // Even the colors of a dark cover give some light.
    let lamp = c * clamp(0.36 / max(max(c.r, max(c.g, c.b)), 0.03), 1.0, 8.0);
    // At most a fifth, for white text to stay readable on it.
    let add = 0.2 * params.glow * edge * calm * params.level * (1.0 - exp(-more * params.density));
    return vec4<f32>(under + lamp * add, a);
}
