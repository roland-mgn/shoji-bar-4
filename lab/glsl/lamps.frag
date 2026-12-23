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
AwBox aw_box = AwBox(ivec2(0), ivec4(0), ivec4(0), vec4(0.0), 0.0);

layout(std140) uniform Params_block_0Fragment { Params _group_1_binding_0_fs; };

Params params = Params(vec4[4](vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0)), vec4[25](vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0)), vec4[16](vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0), vec4(0.0)), vec4(0.0), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);

layout(std140) uniform Where_block_1Fragment { Where _group_1_binding_1_fs; };

layout(location = 0) out vec4 _fs2p_location0;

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

float aw_shape_distance(vec2 px_5) {
    ivec2 _e3 = aw_box.size;
    vec2 half_2 = (vec2(_e3) * 0.5);
    vec4 _e10 = aw_box.radii;
    float _e11 = aw_sd_rounded_box((px_5 - half_2), half_2, _e10);
    return _e11;
}

float aw_coverage(float distance_, float pixel) {
    return clamp((0.5 - (distance_ / pixel)), 0.0, 1.0);
}

vec4 aw_padding_rect() {
    ivec4 _e2 = aw_box.border;
    vec4 b = vec4(_e2);
    int _e9 = aw_box.size.x;
    int _e18 = aw_box.size.y;
    return vec4(b.w, b.x, ((float(_e9) - b.y) - b.w), ((float(_e18) - b.x) - b.z));
}

vec4 aw_content_rect() {
    ivec4 _e2 = aw_box.padding;
    vec4 p_5 = vec4(_e2);
    vec4 _e4 = aw_padding_rect();
    return vec4((_e4.x + p_5.w), (_e4.y + p_5.x), ((_e4.z - p_5.y) - p_5.w), ((_e4.w - p_5.x) - p_5.z));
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
    vec2 i_4 = floor(p_3);
    vec2 f_3 = (p_3 - i_4);
    vec2 u = (((f_3 * f_3) * f_3) * ((f_3 * ((f_3 * 6.0) - vec2(15.0))) + vec2(10.0)));
    vec2 o = vec2((seed * 17.3), (seed * 9.1));
    float _e22 = hash((i_4 + o));
    float _e28 = hash(((i_4 + o) + vec2(1.0, 0.0)));
    float _e34 = hash(((i_4 + o) + vec2(0.0, 1.0)));
    float _e40 = hash(((i_4 + o) + vec2(1.0, 1.0)));
    return mix(mix(_e22, _e28, u.x), mix(_e34, _e40, u.x), u.y);
}

vec4 heard(vec2 px_6) {
    vec4 sum = vec4(0.0);
    float _e3 = params.travel;
    if ((_e3 <= 0.0)) {
        vec4 _e9 = params.past[0];
        return _e9;
    }
    float _e12 = aw_box.scale;
    float away = (distance((px_6 / vec2(_e12)), vec2(48.0, 48.0)) / 344.0);
    float _e23 = params.travel;
    float at_1 = clamp(((away * _e23) * 30.0), 0.0, 15.0);
    vec4 _e33 = sum;
    vec4 _e37 = params.past[0];
    sum = (_e33 + (_e37 * max((1.0 - abs((at_1 - 0.0))), 0.0)));
    vec4 _e47 = sum;
    vec4 _e51 = params.past[1];
    sum = (_e47 + (_e51 * max((1.0 - abs((at_1 - 1.0))), 0.0)));
    vec4 _e61 = sum;
    vec4 _e65 = params.past[2];
    sum = (_e61 + (_e65 * max((1.0 - abs((at_1 - 2.0))), 0.0)));
    vec4 _e75 = sum;
    vec4 _e79 = params.past[3];
    sum = (_e75 + (_e79 * max((1.0 - abs((at_1 - 3.0))), 0.0)));
    vec4 _e89 = sum;
    vec4 _e93 = params.past[4];
    sum = (_e89 + (_e93 * max((1.0 - abs((at_1 - 4.0))), 0.0)));
    vec4 _e103 = sum;
    vec4 _e107 = params.past[5];
    sum = (_e103 + (_e107 * max((1.0 - abs((at_1 - 5.0))), 0.0)));
    vec4 _e117 = sum;
    vec4 _e121 = params.past[6];
    sum = (_e117 + (_e121 * max((1.0 - abs((at_1 - 6.0))), 0.0)));
    vec4 _e131 = sum;
    vec4 _e135 = params.past[7];
    sum = (_e131 + (_e135 * max((1.0 - abs((at_1 - 7.0))), 0.0)));
    vec4 _e145 = sum;
    vec4 _e149 = params.past[8];
    sum = (_e145 + (_e149 * max((1.0 - abs((at_1 - 8.0))), 0.0)));
    vec4 _e159 = sum;
    vec4 _e163 = params.past[9];
    sum = (_e159 + (_e163 * max((1.0 - abs((at_1 - 9.0))), 0.0)));
    vec4 _e173 = sum;
    vec4 _e177 = params.past[10];
    sum = (_e173 + (_e177 * max((1.0 - abs((at_1 - 10.0))), 0.0)));
    vec4 _e187 = sum;
    vec4 _e191 = params.past[11];
    sum = (_e187 + (_e191 * max((1.0 - abs((at_1 - 11.0))), 0.0)));
    vec4 _e201 = sum;
    vec4 _e205 = params.past[12];
    sum = (_e201 + (_e205 * max((1.0 - abs((at_1 - 12.0))), 0.0)));
    vec4 _e215 = sum;
    vec4 _e219 = params.past[13];
    sum = (_e215 + (_e219 * max((1.0 - abs((at_1 - 13.0))), 0.0)));
    vec4 _e229 = sum;
    vec4 _e233 = params.past[14];
    sum = (_e229 + (_e233 * max((1.0 - abs((at_1 - 14.0))), 0.0)));
    vec4 _e243 = sum;
    vec4 _e247 = params.past[15];
    sum = (_e243 + (_e247 * max((1.0 - abs((at_1 - 15.0))), 0.0)));
    vec4 _e257 = sum;
    return _e257;
}

float part_of(vec4 h, int i_1) {
    return (((i_1 % 5) == 3) ? h.z : (((i_1 % 5) == 1) ? h.y : h.x));
}

vec4 in_color(int i_2, float w) {
    int c_6 = (i_2 % 4);
    return mix(vec4(0.0), vec4(w), bvec4((c_6 == 0), (c_6 == 1), (c_6 == 2), (c_6 == 3)));
}

float together(vec4 h_1) {
    vec4 _e3 = params.share;
    vec4 _e7 = params.share;
    return (dot(h_1, _e3) / max(dot(_e7, vec4(1.0)), 0.0001));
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

vec3 blended(vec4 w_1) {
    vec3 c_4 = vec3(0.0);
    vec4 n = (w_1 / vec4(max((((w_1.x + w_1.y) + w_1.z) + w_1.w), 0.0001)));
    vec4 _e15 = params.colors[0];
    vec4 _e22 = params.colors[1];
    vec4 _e30 = params.colors[2];
    vec4 _e38 = params.colors[3];
    c_4 = ((((_e15.xyz * n.x) + (_e22.xyz * n.y)) + (_e30.xyz * n.z)) + (_e38.xyz * n.w));
    float _e46 = params.blend;
    if ((_e46 > 0.0)) {
        vec4 _e52 = params.colors[0];
        vec3 _e54 = to_lab(_e52.xyz);
        vec4 _e60 = params.colors[1];
        vec3 _e62 = to_lab(_e60.xyz);
        vec4 _e69 = params.colors[2];
        vec3 _e71 = to_lab(_e69.xyz);
        vec4 _e78 = params.colors[3];
        vec3 _e80 = to_lab(_e78.xyz);
        vec3 lab = ((((_e54 * n.x) + (_e62 * n.y)) + (_e71 * n.z)) + (_e80 * n.w));
        vec3 _e84 = c_4;
        vec3 _e85 = from_lab(lab);
        float _e88 = params.blend;
        c_4 = mix(_e84, _e85, _e88);
    }
    vec3 _e90 = c_4;
    return _e90;
}

float above(float beat) {
    return max((beat - 0.3), 0.0);
}

vec4 shine(Frag f_1, vec3 color, float light, float more) {
    vec3 c_5 = vec3(0.0);
    ivec2 _e6 = aw_box.size;
    vec2 size = vec2(_e6);
    float gray = dot(color, vec3(0.2126, 0.7152, 0.0722));
    float _e16 = params.strength;
    c_5 = clamp(mix(vec3(gray), color, _e16), vec3(0.0), vec3(1.0));
    float _e26 = params.strength;
    if ((_e26 > 1.0)) {
        vec3 y = vec3(0.2126, 0.7152, 0.0722);
        vec3 _e33 = c_5;
        vec3 _e34 = to_linear(color);
        vec3 _e36 = c_5;
        vec3 _e37 = to_linear(_e36);
        c_5 = (_e33 * pow(min((dot(_e34, y) / max(dot(_e37, y), 1e-5)), 1.0), 0.41666666));
    }
    float _e49 = params.fade;
    float _e61 = params.fade;
    float edge = ((_e61 > 0.0) ? smoothstep(0.0, _e49, min(f_1.px.y, (size.y - f_1.px.y))) : 1.0);
    float _e69 = aw_box.scale;
    vec2 q_2 = (((f_1.px / vec2(_e69)) - vec2(225.0, 62.0)) / vec2(210.0, 74.0));
    float _e82 = params.text;
    float calm = (1.0 - (_e82 * exp(-(dot(q_2, q_2)))));
    float _e92 = params.level;
    float _e97 = params.density;
    float a = clamp((((edge * calm) * _e92) * (1.0 - exp((-(light) * _e97)))), 0.0, 0.92);
    float _e107 = hash(f_1.px);
    float _e114 = params.grain;
    float grain = (((_e107 - 0.5) / 255.0) * _e114);
    vec3 _e116 = c_5;
    vec3 under = clamp(((_e116 * a) + vec3((grain * step(0.01, a)))), vec3(0.0), vec3(a));
    float _e129 = params.glow;
    if ((_e129 <= 0.0)) {
        return vec4(under, a);
    }
    vec3 _e133 = c_5;
    float _e135 = c_5.x;
    float _e137 = c_5.y;
    float _e139 = c_5.z;
    vec3 lamp = (_e133 * clamp((0.36 / max(max(_e135, max(_e137, _e139)), 0.03)), 1.0, 8.0));
    float _e152 = params.glow;
    float _e159 = params.level;
    float _e164 = params.density;
    float add = (((((0.2 * _e152) * edge) * calm) * _e159) * (1.0 - exp((-(more) * _e164))));
    return vec4((under + (lamp * add)), a);
}

vec4 paint(Frag f_2) {
    vec2 p_4 = vec2(0.0);
    vec4 w4_ = vec4(0.0);
    float sum_1 = 0.0;
    float more_1 = 0.0;
    int i_3 = 0;
    vec2 to = vec2(0.0);
    ivec2 _e3 = aw_box.size;
    vec2 size_1 = vec2(_e3);
    float wide = (size_1.x / size_1.y);
    p_4 = (f_2.px / vec2(size_1.y));
    vec2 _e13 = p_4;
    float _e16 = params.uneven;
    float _e18 = p_4.y;
    float _e22 = p_4.x;
    float _e30 = p_4.x;
    float _e34 = p_4.y;
    p_4 = (_e13 + (_e16 * vec2(sin((((_e18 * 3.1) + (_e22 * 1.3)) + 0.7)), cos(((_e30 * 2.7) - (_e34 * 1.1))))));
    vec4 _e43 = heard(f_2.px);
    float _e44 = together(_e43);
    float _e47 = params.lights;
    int count = int((_e47 + 0.5));
    float _e53 = params.soft;
    float far = exp2((1.5 * (_e53 - 0.45)));
    bool loop_init = true;
    while(true) {
        if (!loop_init) {
            int _e280 = i_3;
            i_3 = (_e280 + 1);
        }
        loop_init = false;
        int _e68 = i_3;
        if ((_e68 < count)) {
        } else {
            break;
        }
        {
            int _e70 = i_3;
            float k = float(_e70);
            float _e74 = params.time;
            float _e77 = params.life;
            float _e80 = params.life;
            float lives = ((_e74 / (_e77 + ((_e80 * 0.15454546) * k))) + (k * 0.381));
            float n_1 = floor(lives);
            float age = (lives - n_1);
            float there = (smoothstep(0.0, 0.26, age) * (1.0 - smoothstep(0.7, 1.0, age)));
            float _e110 = hash(vec2((n_1 * 2.3), (k + 5.9)));
            float _e121 = hash(vec2((n_1 + 3.7), (k * 7.1)));
            vec2 born = vec2((fract(((k * 0.4) + 0.1)) + (0.28 * (_e110 - 0.5))), _e121);
            float _e128 = hash(vec2((k + 11.3), (n_1 * 1.9)));
            float way = (6.2832 * _e128);
            float _e141 = params.drift;
            vec2 drift = ((vec2(cos(way), (sin(way) * 0.7)) * (age - 0.5)) * _e141);
            vec2 center = (vec2((wide * born.x), (0.08 + (0.84 * born.y))) + drift);
            float _e154 = params.own;
            float _e160 = params.own;
            int _e161 = i_3;
            float _e162 = part_of(_e43, _e161);
            float beat_1 = (((1.0 - _e154) * _e44) + (_e160 * _e162));
            float _e167 = params.size;
            float _e170 = params.vary;
            float _e172 = hash(vec2(k, n_1));
            float _e177 = params.grow;
            float r_2 = ((_e167 + (_e170 * _e172)) * (0.97 + (_e177 * beat_1)));
            vec2 _e182 = p_4;
            to = (_e182 - center);
            float _e187 = params.stretch;
            if ((_e187 > 0.0)) {
                float _e195 = hash(vec2((n_1 * 3.1), (k + 2.7)));
                float turn = ((6.2832 * _e195) + ((age - 0.5) * 0.8));
                vec2 along = vec2(cos(turn), sin(turn));
                vec2 _e206 = to;
                float part = dot(_e206, along);
                vec2 _e208 = to;
                float _e212 = params.stretch;
                float _e215 = params.stretch;
                to = (_e208 - ((along * part) * (_e212 / (1.0 + _e215))));
            }
            vec2 _e221 = to;
            float d = (length(_e221) / (r_2 * far));
            float _e227 = params.soft;
            float _e238 = params.soft;
            float fall = (((1.0 - _e227) * exp(((-(d) * d) * 1.5))) + (_e238 / ((1.0 + (d * d)) * (1.0 + (d * d)))));
            float _e251 = params.bright;
            float _e254 = params.pulse;
            float w_2 = (((fall * there) * (_e251 + (_e254 * beat_1))) / far);
            vec4 _e259 = w4_;
            int _e260 = i_3;
            float _e265 = params.blend;
            vec4 _e269 = in_color(_e260, (w_2 * mix(1.0, (w_2 * 3.0), _e265)));
            w4_ = (_e259 + _e269);
            float _e271 = sum_1;
            sum_1 = (_e271 + w_2);
            float _e273 = more_1;
            float _e275 = above(beat_1);
            more_1 = (_e273 + (((fall * there) * _e275) / far));
        }
    }
    vec4 _e282 = w4_;
    vec3 _e283 = blended(_e282);
    float _e284 = sum_1;
    float _e285 = more_1;
    vec4 _e286 = shine(f_2, _e283, _e284, _e285);
    return _e286;
}

void main() {
    vec4 at = gl_FragCoord;
    Frag f = Frag(vec2(0.0), ivec2(0), 0.0);
    vec2 _e4 = _group_1_binding_1_fs.size;
    float _e14 = _group_1_binding_1_fs.scale;
    aw_box = AwBox(ivec2(_e4), ivec4(0), ivec4(0), vec4(0.0), _e14);
    Params _e18 = _group_1_binding_0_fs;
    params = _e18;
    float _e25 = _group_1_binding_1_fs.corner.x;
    float _e30 = _group_1_binding_1_fs.corner.y;
    f.px = vec2((at.x - _e25), (_e30 - at.y));
    vec2 _e36 = f.px;
    f.ipx = ivec2(floor(_e36));
    f.pixel = 1.0;
    vec2 _e42 = f.px;
    vec2 _e45 = _group_1_binding_1_fs.size;
    float _e51 = _group_1_binding_1_fs.radius;
    float _e53 = aw_rounded_box_distance(_e42, vec4(0.0, 0.0, _e45), vec4(_e51));
    float _e55 = aw_coverage(_e53, 1.0);
    Frag _e56 = f;
    vec4 _e57 = paint(_e56);
    float _e60 = _group_1_binding_1_fs.opacity;
    _fs2p_location0 = (_e57 * (_e55 * _e60));
    return;
}

