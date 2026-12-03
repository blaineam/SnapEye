// The per-source colour stage: matrix (linear light) -> CDL (linear light) -> optional 3D LUT
// (encoded values). Runs on a camera frame BEFORE keying and compositing, in linear light, and is
// the same arithmetic as `studio_color::Grade::apply_rgb8`, which the golden tests compare against.

struct U {
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
    slope: vec4<f32>,
    offset: vec4<f32>,
    power_sat: vec4<f32>, // power rgb, saturation
    lut: vec4<f32>,       // x = size (0 = no LUT)
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> lut: array<vec4<f32>>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}

fn to_lin(v: f32) -> f32 {
    if (v <= 0.04045) { return v / 12.92; }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn to_enc(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    if (c <= 0.0031308) { return c * 12.92; }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn lut_at(r: i32, g: i32, b: i32, n: i32) -> vec3<f32> {
    return lut[(b * n + g) * n + r].xyz;
}

fn lut_sample(p: vec3<f32>, n: i32) -> vec3<f32> {
    let d = f32(n - 1);
    let x = clamp(p, vec3<f32>(0.0), vec3<f32>(1.0)) * d;
    let fl = min(floor(x), vec3<f32>(d - 1.0));
    let f = x - fl;
    let i = vec3<i32>(fl);
    var o = vec3<f32>(0.0);
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let w = select(1.0 - f.x, f.x, dx == 1) * select(1.0 - f.y, f.y, dy == 1) * select(1.0 - f.z, f.z, dz == 1);
                o += lut_at(i.x + dx, i.y + dy, i.z + dz, n) * w;
            }
        }
    }
    return o;
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let t = textureLoad(src, vec2<i32>(frag.xy), 0);
    let lin = vec3<f32>(to_lin(t.r), to_lin(t.g), to_lin(t.b));
    var m = vec3<f32>(dot(u.m0.xyz, lin), dot(u.m1.xyz, lin), dot(u.m2.xyz, lin));
    m = max(m, vec3<f32>(0.0));
    var c = clamp(m * u.slope.xyz + u.offset.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    c = pow(c, u.power_sat.xyz);
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = clamp(vec3<f32>(l) + (c - vec3<f32>(l)) * u.power_sat.w, vec3<f32>(0.0), vec3<f32>(1.0));
    var e = vec3<f32>(to_enc(c.r), to_enc(c.g), to_enc(c.b));
    let n = i32(u.lut.x);
    if (n > 1) {
        e = clamp(lut_sample(e, n), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return vec4<f32>(e, t.a);
}
