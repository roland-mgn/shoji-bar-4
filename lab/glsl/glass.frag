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
AwBox aw_box = AwBox(ivec2(0), ivec4(0), ivec4(0), vec4(0.0), 0.0);

layout(std140) uniform Params_block_0Fragment { Params _group_1_binding_0_fs; };

Params params = Params(vec4[3](vec4(0.0), vec4(0.0), vec4(0.0)), vec4[3](vec4(0.0), vec4(0.0), vec4(0.0)), vec4(0.0), 0.0, 0.0, 0.0);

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
    vec2 q = ((abs(p) - half_) + vec2(_e26));
    float _e39 = r;
    return ((min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0)))) - _e39);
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
    vec4 p_2 = vec4(_e2);
    vec4 _e4 = aw_padding_rect();
    return vec4((_e4.x + p_2.w), (_e4.y + p_2.x), ((_e4.z - p_2.y) - p_2.w), ((_e4.w - p_2.x) - p_2.z));
}

vec4 over(vec4 src, vec4 dst) {
    return (src + (dst * (1.0 - src.w)));
}

vec4 paint(Frag f_1) {
    float d = 1000000.0;
    float weight = 0.0;
    float alpha = 0.0;
    float black = 0.0;
    int i_1 = 0;
    bool local = false;
    bool local_1 = false;
    bool local_2 = false;
    vec4 color = vec4(0.0);
    float s = aw_box.scale;
    vec2 p_3 = f_1.px;
    float _e7 = params.stick;
    float k = (_e7 * s);
    bool loop_init = true;
    while(true) {
        if (!loop_init) {
            int _e99 = i_1;
            i_1 = (_e99 + 1);
        }
        loop_init = false;
        int _e19 = i_1;
        if ((_e19 < 3)) {
        } else {
            break;
        }
        {
            int _e24 = i_1;
            vec4 look = params.looks[_e24];
            int _e29 = i_1;
            vec4 _e31 = params.rects[_e29];
            vec4 r_1 = (_e31 * s);
            if (!((look.y <= 0.0))) {
                local = (r_1.z <= 0.0);
            } else {
                local = true;
            }
            bool _e43 = local;
            if (_e43) {
                continue;
            }
            float _e53 = aw_rounded_box_distance(p_3, r_1, vec4(min((look.x * s), (min(r_1.z, r_1.w) * 0.5))));
            if ((k > 0.01)) {
                float _e58 = d;
                local_1 = (_e58 < 100000.0);
            } else {
                local_1 = false;
            }
            bool _e62 = local_1;
            if (_e62) {
                float _e63 = d;
                float h = (max((k - abs((_e63 - _e53))), 0.0) / k);
                float _e70 = d;
                d = (min(_e70, _e53) - (((h * h) * k) * 0.25));
            } else {
                float _e77 = d;
                d = min(_e77, _e53);
            }
            float w = (exp((-(max(_e53, 0.0)) / (6.0 * s))) + 1e-5);
            float _e88 = weight;
            weight = (_e88 + w);
            float _e90 = alpha;
            alpha = (_e90 + (look.y * w));
            float _e94 = black;
            black = (_e94 + (look.z * w));
        }
    }
    float _e101 = weight;
    if (!((_e101 <= 0.0))) {
        float _e107 = d;
        local_2 = (_e107 > (30.0 * s));
    } else {
        local_2 = true;
    }
    bool _e112 = local_2;
    if (_e112) {
        return vec4(0.0);
    }
    float _e115 = alpha;
    float _e116 = weight;
    alpha = (_e115 / _e116);
    float _e118 = black;
    float _e119 = weight;
    black = (_e118 / _e119);
    float _e121 = d;
    float _e123 = aw_coverage(_e121, f_1.pixel);
    float _e124 = d;
    float fall = clamp((1.0 - (max((_e124 - (1.0 * s)), 0.0) / (26.0 * s))), 0.0, 1.0);
    float _e140 = params.shadow;
    float _e146 = alpha;
    float shade = ((((_e140 * fall) * fall) * (1.0 - _e123)) * _e146);
    color = vec4(0.0, 0.0, 0.0, shade);
    float _e155 = params.glass_alpha;
    float _e156 = black;
    float _e159 = alpha;
    float fill_a = (mix(_e155, 1.0, _e156) * _e159);
    vec4 _e163 = params.glass;
    vec4 _e168 = color;
    vec4 _e169 = over((vec4((_e163.xyz * fill_a), fill_a) * _e123), _e168);
    color = _e169;
    int _e174 = aw_box.size.y;
    float up = clamp((1.0 - (p_3.y / float(_e174))), 0.0, 1.0);
    float _e182 = d;
    float _e191 = aw_coverage((abs((_e182 + (0.6 * s))) - (0.5 * s)), f_1.pixel);
    float rim = (_e191 * mix(0.13, 0.26, up));
    float _e196 = d;
    float _e203 = black;
    float sheen = ((exp((_e196 / (7.0 * s))) * 0.05) * (1.0 - _e203));
    float _e208 = alpha;
    vec4 _e212 = color;
    vec4 _e213 = over(vec4((((rim + sheen) * _e208) * _e123)), _e212);
    return _e213;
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

