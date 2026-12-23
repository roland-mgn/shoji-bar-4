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
    vec4 colors[4];
    vec4 cover[25];
    vec4 past[16];
    vec4 share;
    float time;
    float level;
    float fade;
    float lights;
    float size;
    float vary;
    float grow;
    float bright;
    float pulse;
    float own;
    float travel;
    float life;
    float drift;
    float soft;
    float uneven;
    float stretch;
    float strength;
    float blend;
    float text;
    float grain;
    float density;
    float glow;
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
    vec2 q_1 = ((abs(p) - half_) + vec2(_e26));
    float _e39 = r;
    return ((min(max(q_1.x, q_1.y), 0.0) + length(max(q_1, vec2(0.0)))) - _e39);
}

float aw_rounded_box_distance(vec2 p_1, vec4 rect, vec4 radii_1) {
    vec2 half_1 = (rect.zw * 0.5);
    float _e9 = aw_sd_rounded_box(((p_1 - rect.xy) - half_1), half_1, radii_1);
    return _e9;
}

float aw_coverage(float distance_, float pixel) {
    return clamp((0.5 - (distance_ / pixel)), 0.0, 1.0);
}

float hash(vec2 p_2) {
    vec3 q = vec3(0.0);
    q = fract((vec3(p_2.xyx) * 0.1031));
    vec3 _e7 = q;
    vec3 _e8 = q;
    vec3 _e9 = q;
    q = (_e7 + vec3(dot(_e8, (_e9.yzx + vec3(33.33)))));
    float _e18 = q.x;
    float _e20 = q.y;
    float _e23 = q.z;
    return fract(((_e18 + _e20) * _e23));
}

float hills(vec2 p_3, float seed) {
    vec2 i_3 = floor(p_3);
    vec2 f_3 = (p_3 - i_3);
    vec2 u = (((f_3 * f_3) * f_3) * ((f_3 * ((f_3 * 6.0) - vec2(15.0))) + vec2(10.0)));
    vec2 o = vec2((seed * 17.3), (seed * 9.1));
    float _e22 = hash((i_3 + o));
    float _e28 = hash(((i_3 + o) + vec2(1.0, 0.0)));
    float _e34 = hash(((i_3 + o) + vec2(0.0, 1.0)));
    float _e40 = hash(((i_3 + o) + vec2(1.0, 1.0)));
    return mix(mix(_e22, _e28, u.x), mix(_e34, _e40, u.x), u.y);
}

float part_of(vec4 h, int i_1) {
    return (((i_1 % 5) == 3) ? h.z : (((i_1 % 5) == 1) ? h.y : h.x));
}

vec4 in_color(int i_2, float w) {
    int c_7 = (i_2 % 4);
    return mix(vec4(0.0), vec4(w), bvec4((c_7 == 0), (c_7 == 1), (c_7 == 2), (c_7 == 3)));
}

vec3 to_linear(vec3 c) {
    return mix(pow(((c + vec3(0.055)) / vec3(1.055)), vec3(2.4)), (c / vec3(12.92)), lessThanEqual(c, vec3(0.04045)));
}

vec3 to_screen(vec3 c_1) {
    vec3 v = max(c_1, vec3(0.0));
    return mix(((1.055 * pow(v, vec3(0.41666666))) - vec3(0.055)), (v * 12.92), lessThanEqual(v, vec3(0.0031308)));
}

vec3 to_lab(vec3 c_2) {
    vec3 _e1 = to_linear(c_2);
    vec3 m = pow(max(vec3(dot(_e1, vec3(0.41222146, 0.53633255, 0.051445995)), dot(_e1, vec3(0.2119035, 0.6806995, 0.10739696)), dot(_e1, vec3(0.08830246, 0.28171885, 0.6299787))), vec3(0.0)), vec3(0.33333334));
    return vec3(dot(m, vec3(0.21045426, 0.7936178, -0.004072047)), dot(m, vec3(1.9779985, -2.4285922, 0.4505937)), dot(m, vec3(0.025904037, 0.78277177, -0.80867577)));
}

vec3 from_lab(vec3 c_3) {
    vec3 r_1 = vec3(dot(c_3, vec3(1.0, 0.39633778, 0.21580376)), dot(c_3, vec3(1.0, -0.105561346, -0.06385417)), dot(c_3, vec3(1.0, -0.08948418, -1.2914855)));
    vec3 m_1 = ((r_1 * r_1) * r_1);
    vec3 _e35 = to_screen(vec3(dot(m_1, vec3(4.0767417, -3.3077116, 0.23096994)), dot(m_1, vec3(-1.268438, 2.6097574, -0.34131938)), dot(m_1, vec3(-0.0041960864, -0.7034186, 1.7076147))));
    return _e35;
}

float above(float beat) {
    return max((beat - 0.3), 0.0);
}

float near(float d) {
    float x_1 = abs(d);
    float y = max((2.0 - x_1), 0.0);
    return ((x_1 < 1.0) ? ((0.6666667 - (x_1 * x_1)) + (((0.5 * x_1) * x_1) * x_1)) : (((y * y) * y) / 6.0));
}

vec3 row(vec4 a, vec4 b, vec4 c_6, vec4 d_1, vec4 e, vec4 x, float last) {
    return (((((a.xyz * x.x) + (b.xyz * x.y)) + (c_6.xyz * x.z)) + (d_1.xyz * x.w)) + (e.xyz * last));
}

vec2 turned(vec2 p_4, float angle) {
    float c_8 = cos(angle);
    float s = sin(angle);
    return vec2(((c_8 * p_4.x) - (s * p_4.y)), ((s * p_4.x) + (c_8 * p_4.y)));
}

void main() {
    uint i = uint(gl_VertexID);
    gl_Position = vec4(((float((i & 1u)) * 4.0) - 1.0), ((float((i >> 1u)) * 4.0) - 1.0), 0.0, 1.0);
    return;
}

