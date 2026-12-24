// A picture of 64 x 43 big pixels, as large as fits, at the bottom left of its box.
//
// params.cells    their colors by number, 6 bits each and 4 to a value, row by row
// params.colors   the colors, premultiplied. The first is nothing
// params.id       which dragon it is
//
// `params` is a copy of all of them for every pixel of the screen, which for a whole picture takes
// seventy times longer than drawing it. So only `id` is read from there, which leaves the copy
// out, and the rest where it lies, in `aw_params`. What is drawn now is at its start.

const WIDE: i32 = 64;
const HIGH: i32 = 43;

fn cell(at: u32, x: i32, y: i32) -> vec4<f32> {
    if (x < 0 || y < 0 || x >= WIDE || y >= HIGH) {
        return vec4<f32>(0.0);
    }
    let i = y * WIDE + x;
    let n = i / 4;
    let four = u32(aw_params[at].cells[n / 4][n % 4]);
    return aw_params[at].colors[(four >> u32((i % 4) * 6)) & 63u];
}

fn paint(f: Frag) -> vec4<f32> {
    let size = vec2<f32>(aw_box.size);
    let grid = vec2<f32>(f32(WIDE), f32(HIGH));
    // Each a whole number of the screen's pixels, if that isn't much smaller.
    let fits = min(size.x / grid.x, size.y / grid.y);
    let k = select(fits, floor(fits), floor(fits) > fits * 0.85);
    let from_ = vec2<f32>(0.0, size.y - grid.y * k);
    // Each is flat, and only the screen's pixels on an edge are of both sides: that keeps them all
    // the same size, whatever the scale is.
    let q = (f.px - from_) / k - 0.5;
    let c = vec2<i32>(floor(q));
    let t = clamp((fract(q) - 0.5) * k + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let at = select(1u, 0u, aw_params[0].id == params.id);
    let above = mix(cell(at, c.x, c.y), cell(at, c.x + 1, c.y), t.x);
    let below = mix(cell(at, c.x, c.y + 1), cell(at, c.x + 1, c.y + 1), t.x);
    return mix(above, below, t.y);
}
