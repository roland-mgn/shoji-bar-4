#version 300 es

precision highp float;
precision highp int;

struct AwGlobals {
    vec2 viewport;
    vec2 _pad;
};
struct Frag {
    vec2 px;
    ivec2 ipx;
    float pixel;
};
struct AwBox {
    ivec2 size;
    ivec4 border;
    ivec4 padding;
    vec4 radii;
    float scale;
};
struct AwInput {
    vec2 origin;
    vec2 texel;
    vec2 limit;
    float k;
};
struct Params {
    vec4 rects[3];
    vec4 looks[3];
    vec4 glass;
    float glass_alpha;
    float shadow;
    float stick;
};
struct Where {
    vec2 size;
    vec2 corner;
    float scale;
    float radius;
    float opacity;
};

vec2 aw_input_at(vec2 px, AwInput input_) {
    vec2 t = clamp(((px * input_.k) + input_.origin), vec2(0.5), (input_.limit - vec2(0.5)));
    return (t * input_.texel);
}

float aw_sd_rounded_box(vec2 p, vec2 half_, vec4 radii) {
    float r = 0.0;
    if ((p.x < 0.0)) {
        r = ((p.y < 0.0) ? radii.x : radii.w);
    } else {
        r = ((p.y < 0.0) ? radii.y : radii.z);
    }
    float _e19 = r;
    r = min(_e19, min(half_.x, half_.y));
    float _e26 = r;
    vec2 q = ((abs(p) - half_) + vec2(_e26));
    float _e39 = r;
    return ((min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0)))) - _e39);
}

float aw_rounded_box_distance(vec2 p_1, vec4 rect, vec4 radii_1) {
    vec2 half_1 = (rect.zw * 0.5);
    float _e9 = aw_sd_rounded_box(((p_1 - rect.xy) - half_1), half_1, radii_1);
    return _e9;
}

float aw_coverage(float distance_, float pixel) {
    return clamp((0.5 - (distance_ / pixel)), 0.0, 1.0);
}

vec4 over(vec4 src, vec4 dst) {
    return (src + (dst * (1.0 - src.w)));
}

void main() {
    uint i = uint(gl_VertexID);
    gl_Position = vec4(((float((i & 1u)) * 4.0) - 1.0), ((float((i >> 1u)) * 4.0) - 1.0), 0.0, 1.0);
    return;
}

