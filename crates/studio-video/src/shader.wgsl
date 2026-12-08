// One shader for every draw the compositor makes: a layer of a scene, a whole scene moved or
// faded by a transition, a stinger, or a flat colour (the dip). Work is done in encoded
// (gamma) space on purpose: that is how the pictures are stored, how the luma key in
// studio-core is defined, and what makes the output identical on every GPU.

struct Draw {
    canvas: vec2<f32>,
    center: vec2<f32>,
    size: vec2<f32>,
    rot: vec2<f32>,      // cos, sin (clockwise on screen)
    crop: vec4<f32>,     // left, top, right, bottom as fractions
    color: vec4<f32>,    // solid colour (kind 1) or the chroma key colour
    key: vec4<f32>,      // luma: threshold, softness, invert, _ ; chroma: similarity, smoothness, _, _
    wipe: vec4<f32>,     // direction (0 none, 1 left, 2 right, 3 up, 4 down), edge, softness, _
    opacity: f32,
    mirror: f32,
    kind: u32,           // 0 texture, 1 solid colour
    keymode: u32,        // 0 none, 1 luma, 2 chroma
    key2: vec4<f32>,     // chroma: despill strength, erode px, feather px, _
    garbage: vec4<f32>,  // chroma: x0, y0, x1, y1 in picture uv; outside is thrown away
    holdout: vec4<f32>,  // chroma: x0, y0, x1, y1 in picture uv; inside is kept whole
    texel: vec4<f32>,    // 1/width, 1/height of the source picture, _, _
    key3: vec4<f32>,     // chroma: light wrap amount, wrap radius px, _, _
    style: vec4<f32>,    // tile: corner radius px, border px, shadow blur px, _
    border_col: vec4<f32>,
    turn: vec4<f32>,     // picture turned inside its tile: cos, sin, picture width px, height px (zero: off)
};

@group(0) @binding(0) var<uniform> d: Draw;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@group(0) @binding(3) var behind: texture_2d<f32>;

struct VOut { @builtin(position) pos: vec4<f32>, };

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    // One big triangle covering the canvas.
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: VOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

fn luma709(c: vec3<f32>) -> f32 {
    return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
}

fn cbcr(c: vec3<f32>) -> vec2<f32> {
    let y = luma709(c);
    return vec2<f32>((c.b - y) / 1.8556, (c.r - y) / 1.5748);
}

fn chroma_matte(c: vec3<f32>) -> f32 {
    let dist = length(cbcr(c) - cbcr(d.color.rgb));
    let t = clamp((dist - d.key.x) / max(d.key.y, 0.0001), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn despill(c: vec3<f32>) -> vec3<f32> {
    // Pull the key colour's dominant channel down to the higher of the other two.
    var out = c;
    let k = d.color.rgb;
    if (k.g >= k.r && k.g >= k.b) {
        out.g = c.g - max(0.0, c.g - max(c.r, c.b)) * d.key2.x;
    } else if (k.b >= k.r && k.b >= k.g) {
        out.b = c.b - max(0.0, c.b - max(c.r, c.g)) * d.key2.x;
    } else {
        out.r = c.r - max(0.0, c.r - max(c.g, c.b)) * d.key2.x;
    }
    return out;
}

fn uv_in(p: vec2<f32>, r: vec4<f32>) -> bool {
    return p.x >= r.x && p.y >= r.y && p.x <= r.z && p.y <= r.w;
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let dd = frag.xy - d.center;
    let local = vec2<f32>(d.rot.x * dd.x + d.rot.y * dd.y, -d.rot.y * dd.x + d.rot.x * dd.y);
    var uv = local / d.size + vec2<f32>(0.5, 0.5);
    if (uv.x < 0.0 || uv.x >= 1.0 || uv.y < 0.0 || uv.y >= 1.0) {
        discard;
    }
    // Rounded rectangle distance (pixels, negative inside) for tile styling and shadows.
    var half = d.size * 0.5;
    if (d.kind == 2u) { half = half - vec2<f32>(d.style.z, d.style.z); }
    let rr = min(d.style.x, min(half.x, half.y));
    let qq = abs(local) - half + vec2<f32>(rr, rr);
    let sd = length(max(qq, vec2<f32>(0.0, 0.0))) + min(max(qq.x, qq.y), 0.0) - rr;
    if (d.kind == 2u) {
        let s = 0.5 * pow(1.0 - clamp(sd / max(d.style.z, 1.0), 0.0, 1.0), 2.0);
        return vec4<f32>(0.0, 0.0, 0.0, s * d.opacity);
    }
    var rgba = d.color;
    var cuv = vec2<f32>(0.0, 0.0);
    if (d.kind == 0u) {
        if (d.mirror > 0.5) { uv.x = 1.0 - uv.x; }
        if (d.turn.z > 0.0) {
            // The picture is turned about the tile's centre, then trimmed by `crop` (its own sides).
            let p = (uv - vec2<f32>(0.5, 0.5)) * d.size;
            let q = vec2<f32>(d.turn.x * p.x + d.turn.y * p.y, -d.turn.y * p.x + d.turn.x * p.y);
            uv = q / d.turn.zw + vec2<f32>(0.5, 0.5);
            if (uv.x < 0.0 || uv.x >= 1.0 || uv.y < 0.0 || uv.y >= 1.0) {
                discard;
            }
        }
        cuv = vec2<f32>(
            d.crop.x + uv.x * (1.0 - d.crop.x - d.crop.z),
            d.crop.y + uv.y * (1.0 - d.crop.y - d.crop.w));
        rgba = textureSampleLevel(tex, smp, cuv, 0.0);
    }
    var a = rgba.a * d.opacity;
    if (d.keymode == 1u) {
        var l = luma709(rgba.rgb);
        if (d.key.z > 0.5) { l = 1.0 - l; }
        var k = 0.0;
        if (d.key.y <= 0.0) {
            if (l > d.key.x) { k = 1.0; }
        } else {
            let t = clamp((l - d.key.x) / d.key.y, 0.0, 1.0);
            k = t * t * (3.0 - 2.0 * t);
        }
        a = a * k;
    } else if (d.keymode == 2u) {
        // Chroma key. `color` is the key colour (kind is 0 here).
        let erode = i32(d.key2.y);
        let feather = i32(d.key2.z);
        let wrap_r = select(0, i32(d.key3.y), d.key3.x > 0.0);
        var reach = max(erode, feather);
        if (d.key3.x > 0.0) { reach = max(reach, wrap_r); }
        let raw = chroma_matte(rgba.rgb);
        var lo = raw;
        var lo_wrap = raw;
        var sum = 0.0;
        var n = 0.0;
        for (var j = -reach; j <= reach; j = j + 1) {
            for (var i = -reach; i <= reach; i = i + 1) {
                let tap = textureSampleLevel(tex, smp, cuv + vec2<f32>(f32(i), f32(j)) * d.texel.xy, 0.0);
                let m = chroma_matte(tap.rgb);
                if (abs(i) <= erode && abs(j) <= erode) { lo = min(lo, m); }
                if (abs(i) <= wrap_r) { lo_wrap = min(lo_wrap, m); }
                if (abs(i) <= feather && abs(j) <= feather) { sum = sum + m; n = n + 1.0; }
            }
        }
        var m = raw;
        if (erode > 0) { m = lo; }
        if (feather > 0) { m = min(m, sum / max(n, 1.0)); }
        // Holdout keeps the subject whole; garbage removes everything outside its box.
        if (uv_in(cuv, d.holdout)) { m = 1.0; }
        if (!uv_in(cuv, d.garbage)) { m = 0.0; }
        a = a * m;
        var fg = despill(rgba.rgb);
        if (d.key3.x > 0.0) {
            // Light wrap: the (blurred) picture behind bleeds into the subject's edge.
            let step = max(d.key3.y * 0.5, 1.0);
            var bgsum = vec3<f32>(0.0, 0.0, 0.0);
            for (var j = -2; j <= 2; j = j + 1) {
                for (var i = -2; i <= 2; i = i + 1) {
                    let p = (frag.xy + vec2<f32>(f32(i), f32(j)) * step) / d.canvas;
                    bgsum = bgsum + textureSampleLevel(behind, smp, p, 0.0).rgb;
                }
            }
            let edge = (1.0 - lo_wrap) * m;
            fg = mix(fg, bgsum / 25.0, d.key3.x * edge);
        }
        rgba = vec4<f32>(fg, rgba.a);
    }
    if (d.wipe.x > 0.5) {
        let x = frag.x / d.canvas.x;
        let y = frag.y / d.canvas.y;
        var u = x;
        if (d.wipe.x > 1.5 && d.wipe.x < 2.5) { u = 1.0 - x; }
        else if (d.wipe.x > 2.5 && d.wipe.x < 3.5) { u = y; }
        else if (d.wipe.x > 3.5) { u = 1.0 - y; }
        var cov = 0.0;
        if (d.wipe.z <= 0.0) {
            if (u < d.wipe.y) { cov = 1.0; }
        } else {
            cov = clamp((d.wipe.y - u) / d.wipe.z, 0.0, 1.0);
        }
        a = a * cov;
    }
    var outc = rgba.rgb;
    if (d.style.x > 0.0 || d.style.y > 0.0) {
        a = a * clamp(0.5 - sd, 0.0, 1.0);
        if (d.style.y > 0.0) {
            let bm = clamp(sd + d.style.y + 0.5, 0.0, 1.0) * d.border_col.a;
            outc = mix(outc, d.border_col.rgb, bm);
        }
    }
    return vec4<f32>(outc, a);
}
