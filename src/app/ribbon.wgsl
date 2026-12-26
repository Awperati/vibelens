// A twisting ribbon behind the first pages.
// A band of fine strands runs from the bottom right to the top left. Each strand's offset is scaled
// by the cosine of a travelling phase, so the band twists, and strands meet where it is edge-on.

struct Look {
    // Width by height, seconds, how strong the ribbon is, how strong the swirl behind it is.
    a: vec4<f32>,
    // Dark, whether the screen wants linear colours, how much calmer it is behind the text, and half
    // the width of the text.
    b: vec4<f32>,
    back: vec4<f32>,
}
@group(0) @binding(0) var<uniform> look: Look;

struct Out {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// One triangle covers everything.
@vertex
fn vertex(@builtin(vertex_index) i: u32) -> Out {
    let p = vec2(f32(i32(i & 1u) * 4 - 1), f32(i32(i >> 1u) * 4 - 1));
    return Out(vec4(p, 0.0, 1.0), p * 0.5 + 0.5);
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2(41.3, 289.1))) * 43758.55);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
        mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x),
        f.y,
    );
}

fn clouds(start: vec2<f32>) -> f32 {
    var p = start;
    var v = 0.0;
    var a = 0.5;
    for (var k = 0; k < 4; k++) {
        v += a * noise(p);
        p = mat2x2(1.6, 1.2, -1.2, 1.6) * p;
        a *= 0.5;
    }
    return v;
}

fn swirl(uv: vec2<f32>, wide: f32, t: f32) -> f32 {
    let p = (uv - 0.5) * vec2(wide, 1.0) * 1.7;
    let s = t * 0.034;
    let q = vec2(clouds(p + vec2(0.0, s)), clouds(p + vec2(5.2, 1.3) - s));
    let w = vec2(clouds(p + 2.6 * q + vec2(1.7, 9.2) + s * 1.4), clouds(p + 2.6 * q + vec2(8.3, 2.8) - s * 1.2));
    return clouds(p + 3.0 * w);
}

const STRANDS: i32 = 64;
const GLOW_AT: f32 = 0.38;
const HALO: f32 = 0.02;

// The light of the ribbon, and how much it covers.
fn ribbon(uv: vec2<f32>, wide: f32, t: f32, size: f32, dark: f32) -> vec4<f32> {
    let corner = vec2(wide, 0.0);
    let other = vec2(0.0, 1.0);
    let along = normalize(other - corner);
    let extra = along * 0.3 * length(other - corner);
    let from_ = corner - extra;
    let to = other + extra;
    let long = length(to - from_);
    let q = vec2(uv.x * wide, uv.y) - from_;
    let tt = t * 0.12;
    let u = dot(q, along) / long;
    let s = dot(q, vec2(-along.y, along.x));
    let c = size * (0.07 * sin(u * 4.2 + tt * 1.3) + 0.045 * sin(u * 8.7 - tt * 0.9 + 1.3));
    let phase = u * 5.2 + tt * 1.6 + 0.9 * sin(u * 2.6 - tt * 0.7);
    let half = size * (0.2 + 0.08 * sin(u * 3.1 + tt * 0.5)) * (0.5 + 0.5 * sin(clamp(u, 0.0, 1.0) * 3.1416));
    let turn = cos(phase);
    let face = sin(phase);
    let span = abs(half * turn) + 0.03 * size;
    let spot = exp(-pow((u - GLOW_AT) * long / (0.11 * size), 2.0) - pow((s - c) / (0.07 * size), 2.0));
    if (abs(s - c) > 2.6 * (span + HALO) && spot < 0.004) {
        return vec4(0.0);
    }
    let pinch = 1.0 - smoothstep(0.0, 0.35, abs(turn));
    let thin = 0.0021 * size * (1.0 + 0.6 * pinch);
    var sum = 0.0;
    var front = 0.0;
    if (abs(s - c) < abs(half * turn) + 0.012 * size + 0.012) {
        for (var k = 0; k < STRANDS; k++) {
            let n = f32(k);
            let f = (n + 0.5) / f32(STRANDS) - 0.5;
            let at = c + f * 2.0 * half * turn + 0.006 * size * sin(u * 31.0 + n * 2.17 + tt * 3.0)
                + 0.003 * sin(u * 77.0 + n * 5.3);
            let e = (s - at) / thin;
            let l = exp(-e * e) * (1.0 - abs(f) * 1.2);
            sum += l;
            front += l * (f + 0.5);
        }
    }
    // Bunched strands would add up to a bright spot, so they are spread out again.
    let dense = (2.0 * half * abs(turn) + 2.0 * thin) / (f32(STRANDS) * thin * 1.2);
    sum *= dense;
    front *= dense;
    let ends = smoothstep(-0.05, 0.18, u) * (1.0 - smoothstep(0.78, 1.05, u));
    let glow = exp(-pow((s - c) / (span + HALO), 2.0)) * 0.78;
    let light = (sum * 1.6 + glow * 0.7 * dark + spot * 2.2 * dark) * ends;
    let side = mix(0.5, front / max(sum, 0.001), smoothstep(0.0, 0.45, abs(turn)));
    let facing = smoothstep(-0.35, 0.35, face);
    let night = mix(
        mix(vec3(0.02, 0.1, 0.42), vec3(0.1, 0.36, 0.88), 0.2 + 0.4 * side),
        mix(vec3(0.6, 0.94, 1.0), vec3(0.85, 1.0, 1.0), side),
        facing,
    );
    // On white, light cannot be added, so the strands are deeper instead.
    let day = mix(
        mix(vec3(0.16, 0.3, 0.8), vec3(0.24, 0.45, 0.95), side),
        mix(vec3(0.4, 0.68, 0.98), vec3(0.55, 0.8, 1.0), side),
        facing,
    );
    var colour = mix(day, night, dark);
    colour = mix(colour, vec3(0.55, 0.97, 1.0), 0.9 * spot * dark);
    let cover = 1.0 - exp(-sum * 1.6 * ends * 1.8);
    return vec4(colour * (1.0 - exp(-light * 1.8)), cover);
}

fn linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

@fragment
fn fragment(in: Out) -> @location(0) vec4<f32> {
    let wide = look.a.x;
    let t = look.a.y;
    let dark = look.b.x;
    var c = look.back.rgb;
    if (look.a.w > 0.0) {
        let f = swirl(in.uv, wide, t);
        let tint = mix(vec3(0.62, 0.78, 0.96), vec3(0.09, 0.36, 0.62), dark);
        c = mix(c, tint, smoothstep(0.3, 0.85, f) * look.a.w);
    }
    // Behind the text the ribbon is calmer.
    let away = pow(abs(in.uv - vec2(0.5, 0.58)) / vec2(look.b.w, 0.3), vec2(4.0));
    let calm = 1.0 - look.b.z * (1.0 - smoothstep(0.9, 1.7, pow(away.x + away.y, 0.25)));
    let strong = look.a.z * calm;
    let r = ribbon(in.uv, wide, t, 1.95 * clamp(wide, 0.6, 1.0), dark);
    let night = c * (1.0 - r.a * strong) + r.rgb * 1.5 * strong;
    let day = mix(c, r.rgb / max(1.0 - exp(-r.a * 3.0), 0.05), r.a * strong * 0.75);
    c = mix(mix(c, day, step(0.004, r.a)), night, dark);
    // A soft limit keeps the brightest part blue.
    let most = max(c.r, max(c.g, c.b));
    if (dark > 0.5 && most > 0.86) {
        c *= (0.86 + 0.14 * (1.0 - exp(-(most - 0.86) / 0.14))) / most;
    }
    // Hides the steps between very similar dark colours.
    c += (hash(in.at.xy) - 0.5) / 255.0;
    return vec4(select(c, linear(max(c, vec3(0.0))), look.b.y > 0.5), 1.0);
}
