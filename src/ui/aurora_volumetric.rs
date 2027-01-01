use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{
    self, Color32, Painter, Pos2, Rect, Rounding, Shape, TextureHandle, TextureOptions,
};
use eframe::glow::{self, HasContext as _};

use crate::ui::themes::{build_rounded_rect_clip_poly, splitmix64};

const FJORD_SHORE_V: f32 = 0.125;
const AURORA_FBO_W: i32 = 256;
const AURORA_FBO_H: i32 = 144;
const SKY_FBO_POOL_SLOTS: usize = 4;
const AURORA_VOLUMETRIC_STEPS: usize = 28;
const AURORA_CPU_TEX_CACHE_ID: &str = "oxidestrap_volumetric_aurora_cpu_tex_cache";
const MAX_CPU_AURORA_TEXTURES: usize = 8;

/// 0 = untried, 1 = compiled & ready, 2 = failed (fall back to CPU volumetric texture)
static GPU_AURORA_STATUS: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SkyPassCacheKey {
    time_bucket: i64,
    seed: u64,
    aspect_bucket: u16,
    intensity_bits: u32,
}

impl SkyPassCacheKey {
    #[inline]
    fn from_params(time_f32: f32, seed: u64, eff_aspect: f32, intensity: f32) -> Self {
        let safe_t = if time_f32.is_finite() { time_f32 } else { 0.0 };
        let safe_aspect = if eff_aspect.is_finite() { eff_aspect } else { 1.6 };
        let safe_intensity = if intensity.is_finite() { intensity } else { 1.0 };
        Self {
            time_bucket: (safe_t * 24.0).floor() as i64,
            seed,
            aspect_bucket: (safe_aspect * 20.0).round().clamp(0.0, u16::MAX as f32) as u16,
            intensity_bits: safe_intensity.to_bits(),
        }
    }
}

#[derive(Clone, Copy)]
struct SkyFboSlot {
    fbo: glow::Framebuffer,
    sky_tex: glow::Texture,
    last_key: Option<SkyPassCacheKey>,
    last_used_seq: u64,
}

#[inline]
fn pick_sky_lru_slot_idx(
    states: &[(Option<SkyPassCacheKey>, u64); SKY_FBO_POOL_SLOTS],
    key: SkyPassCacheKey,
) -> (usize, bool) {
    for (idx, &(slot_key, _)) in states.iter().enumerate() {
        if slot_key == Some(key) {
            return (idx, true);
        }
    }
    let victim = states
        .iter()
        .enumerate()
        .find_map(|(i, &(k, _))| k.is_none().then_some(i))
        .unwrap_or_else(|| {
            states
                .iter()
                .enumerate()
                .min_by_key(|(_, &(_, seq))| seq)
                .map(|(i, _)| i)
                .unwrap_or(0)
        });
    (victim, false)
}

#[derive(Clone, Copy)]
struct GlAuroraProgram {
    gl_ctx_id: usize,
    sky_program: glow::Program,
    comp_program: glow::Program,
    vao: Option<glow::VertexArray>,
    sky_slots: [SkyFboSlot; SKY_FBO_POOL_SLOTS],
    lru_seq: u64,
    u_sky_fbo_size_px: Option<glow::UniformLocation>,
    u_sky_eff_aspect: Option<glow::UniformLocation>,
    u_sky_seed: Option<glow::UniformLocation>,
    u_sky_time: Option<glow::UniformLocation>,
    u_sky_intensity: Option<glow::UniformLocation>,
    u_comp_sky_tex: Option<glow::UniformLocation>,
    u_comp_rect_px: Option<glow::UniformLocation>,
    u_comp_radii_px: Option<glow::UniformLocation>,
    u_comp_seed: Option<glow::UniformLocation>,
    u_comp_time: Option<glow::UniformLocation>,
    u_comp_intensity: Option<glow::UniformLocation>,
}

impl GlAuroraProgram {
    fn acquire_sky_slot(&mut self, key: SkyPassCacheKey) -> (usize, bool) {
        let states = self.sky_slots.map(|s| (s.last_key, s.last_used_seq));
        let (idx, hit) = pick_sky_lru_slot_idx(&states, key);
        self.lru_seq = self.lru_seq.wrapping_add(1);
        self.sky_slots[idx].last_key = Some(key);
        self.sky_slots[idx].last_used_seq = self.lru_seq;
        (idx, hit)
    }
}

thread_local! {
    static GL_AURORA_CACHE: RefCell<Option<GlAuroraProgram>> = const { RefCell::new(None) };
}

const VERT_BODY: &str = r#"
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const SKY_FRAG_BODY: &str = r#"
uniform vec2 u_fbo_size_px;
uniform float u_eff_aspect;
uniform vec4 u_seed;
uniform float u_time;
uniform float u_intensity;

out vec4 f_color;

const float FJORD_SHORE_V = 0.125;

mat2 rot2(float a) {
    float c = cos(a);
    float s = sin(a);
    return mat2(c, s, -s, c);
}

float tri_wave(float x) {
    return clamp(abs(fract(x) - 0.5), 0.01, 0.49);
}

vec2 tri2(vec2 p) {
    return vec2(tri_wave(p.x) + tri_wave(p.y), tri_wave(p.y + tri_wave(p.x)));
}

float tri_noise_2d(vec2 p, mat2 drift_rot) {
    float z = 1.8;
    float z2 = 2.5;
    float rz = 0.0;
    p = rot2(p.x * 0.06) * p;
    vec2 bp = p;
    for (int i = 0; i < 4; i++) {
        vec2 dg = drift_rot * (tri2(bp * 1.85) * 0.75);
        p -= dg / z2;
        bp *= 1.30;
        z2 *= 0.45;
        z *= 0.42;
        p *= 1.21 + (rz - 1.0) * 0.02;
        rz += tri_wave(p.x + tri_wave(p.y)) * z;
        p = mat2(0.95534, 0.29552, -0.29552, 0.95534) * p;
    }
    return clamp(1.0 / pow(max(rz * 29.0, 0.05), 1.3), 0.0, 0.55);
}

vec3 polar_sky_linear(float v) {
    float sky_t = clamp((v - FJORD_SHORE_V) / (1.0 - FJORD_SHORE_V), 0.0, 1.0);
    vec3 horizon = vec3(0.0045, 0.0175, 0.0310);
    vec3 mid_sky = vec3(0.0028, 0.0095, 0.0225);
    vec3 zenith  = vec3(0.0018, 0.0042, 0.0135);
    vec3 low = mix(horizon, mid_sky, smoothstep(0.0, 0.45, sky_t));
    return mix(low, zenith, smoothstep(0.35, 1.0, sky_t));
}

float aurora_macro_bands(vec2 xz, float t_s) {
    float z1 = 2.55
        + 0.52 * sin(xz.x * 0.62 + t_s * 0.20 + u_seed.x)
        + 0.22 * cos(xz.x * 1.18 - t_s * 0.14 + u_seed.y);
    float d1 = (xz.y - z1) * 1.65;
    float b1 = exp(-(d1 * d1));
    float cx1 = 0.22 * sin(t_s * 0.11 + u_seed.z);
    float lx1 = (xz.x - cx1) * 0.36;
    float lat1 = exp(-(lx1 * lx1));
    b1 *= lat1;

    float z2 = 4.15
        + 0.68 * sin(xz.x * 0.46 - t_s * 0.15 + u_seed.y + 1.65)
        + 0.28 * cos(xz.x * 0.90 + t_s * 0.11 + u_seed.x);
    float d2 = (xz.y - z2) * 1.40;
    float b2 = exp(-(d2 * d2));
    float cx2 = -0.35 + 0.28 * cos(t_s * 0.09 + u_seed.x);
    float lx2 = (xz.x - cx2) * 0.30;
    float lat2 = exp(-(lx2 * lx2));
    b2 *= lat2 * 0.52;

    return clamp(b1 + b2, 0.0, 1.25);
}

vec4 march_volumetric_aurora(vec3 ro, vec3 rd, float t_s) {
    float elev = rd.y / max(rd.z, 0.25);
    float elev_window = smoothstep(0.10, 0.24, elev) * (1.0 - smoothstep(0.56, 0.78, elev));
    if (rd.y <= 0.015 || elev_window <= 0.002) {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }

    mat2 drift_rot = rot2(t_s * 0.075 + u_seed.z * 0.25);
    vec3 col_rose    = vec3(0.92, 0.18, 0.58);
    vec3 col_emerald = vec3(0.03, 0.96, 0.38);
    vec3 col_mint    = vec3(0.65, 1.00, 0.84);
    vec3 col_teal    = vec3(0.05, 0.62, 0.84);
    vec3 col_violet  = vec3(0.44, 0.12, 0.94);

    vec3 acc = vec3(0.0);
    float trans = 1.0;
    const int STEPS = 28;
    const float INV_STEPS = 1.0 / 28.0;
    float prev_fi = 0.0;

    for (int i = 0; i < STEPS; i++) {
        float u_step = (float(i) + 0.5) * INV_STEPS;
        float fi = pow(max(u_step, 0.0001), 1.15);
        float dh = max(fi - prev_fi, INV_STEPS * 0.5);
        prev_fi = fi;

        float h = mix(0.72, 2.15, fi);
        float t_hit = (h - ro.y) / max(rd.y, 0.028);
        vec3 p = ro + rd * t_hit;

        vec2 field_tilt = vec2(0.018, -0.024) * (h - 0.72);
        float macro = aurora_macro_bands(p.xz + field_tilt * 3.0, t_s);
        if (macro < 0.015) {
            continue;
        }

        vec2 sample_xz = p.xz * 0.30 + field_tilt + u_seed.xy * 0.28 + vec2(0.0, -t_s * 0.045);
        float n = tri_noise_2d(sample_xz, drift_rot);
        float n_crisp = smoothstep(0.048, 0.24, n) * 0.72 + max(n - 0.04, 0.0) * 1.40;

        float vert_env = smoothstep(0.0, 0.12, fi) * exp(-1.55 * fi);
        float dist_fade = exp(-0.045 * t_hit);
        float macro_w = smoothstep(0.015, 0.055, macro);
        float dens = n_crisp * (0.03 * macro_w + 1.05 * max(macro - 0.015, 0.0)) * vert_env * dist_fade;

        vec3 em = mix(col_emerald, col_teal, smoothstep(0.18, 0.46, fi));
        em = mix(em, col_violet, smoothstep(0.36, 0.78, fi));

        float hot = smoothstep(0.12, 0.32, n);
        em = mix(em, col_mint, hot * (1.0 - smoothstep(0.06, 0.38, fi)) * 0.70);

        float rose_w = (1.0 - smoothstep(0.0, 0.14, fi)) * smoothstep(0.09, 0.26, n);
        em = mix(em, col_rose, rose_w * 0.58);

        acc += em * dens * dh * 6.0 * elev_window * trans;
        trans *= exp(-dens * dh * 2.8 * elev_window);
        if (trans < 0.025) {
            break;
        }
    }

    return vec4(acc * u_intensity, trans);
}

void main() {
    vec2 uv = clamp(gl_FragCoord.xy / max(u_fbo_size_px, vec2(1.0)), 0.0, 1.0);
    float v = mix(FJORD_SHORE_V, 1.0, uv.y);
    float ndc_x = uv.x * 2.0 - 1.0;
    vec3 ro = vec3(0.0, 0.35, 0.0);
    vec3 rd = normalize(vec3(ndc_x * u_eff_aspect * 0.84, (v - FJORD_SHORE_V) * 0.92, 1.0));

    vec3 sky = polar_sky_linear(v);
    vec4 aur = march_volumetric_aurora(ro, rd, u_time);
    vec3 sky_and_aur = sky + aur.rgb;
    vec3 mapped_rgb = clamp(sky_and_aur / (vec3(1.0) + sky_and_aur * 0.42), 0.0, 1.0);
    // Perceptual sqrt packing preserves sub-LSB dark-sky precision inside standard GL_RGBA8.
    f_color = vec4(sqrt(mapped_rgb), clamp(aur.a, 0.0, 1.0));
}
"#;

const COMP_FRAG_BODY: &str = r#"
uniform sampler2D u_sky_tex;
uniform vec4 u_rect_px;
uniform vec4 u_radii_px;
uniform vec4 u_seed;
uniform float u_time;
uniform float u_intensity;

out vec4 f_color;

const float FJORD_SHORE_V = 0.125;

float sd_rounded_box(vec2 p, vec2 b, vec4 r) {
    vec2 rr = (p.x > 0.0) ? r.xy : r.zw;
    float rad = (p.y > 0.0) ? rr.x : rr.y;
    vec2 q = abs(p) - b + vec2(rad);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - rad;
}

float hash11(float p) {
    return fract(sin(p * 127.1 + 31.7) * 43758.5453123);
}

float hash21(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
}

float ign(vec2 frag_xy) {
    return fract(52.9829189 * fract(0.06711056 * frag_xy.x + 0.00583715 * frag_xy.y));
}

float value_noise1d(float x) {
    float i = floor(x);
    float f = fract(x);
    float u = f * f * (3.0 - 2.0 * f);
    return mix(hash11(i), hash11(i + 1.0), u);
}

float ridged_fbm1d(float x) {
    float sum = 0.0;
    float amp = 0.54;
    float freq = 1.0;
    for (int i = 0; i < 4; i++) {
        float n = 1.0 - abs(value_noise1d(x * freq) * 2.0 - 1.0);
        sum += n * n * amp;
        freq *= 2.13;
        amp *= 0.48;
    }
    return sum;
}

float eff_aspect_from_size(vec2 sz) {
    float raw = clamp(sz.x / max(sz.y, 1.0), 0.75, 3.6);
    return mix(raw, sqrt(raw * 1.65), 0.42);
}

float far_ridge_v(float x_world, float seed_w) {
    float xs = x_world * 1.85;
    float saddle = 1.0 - 0.52 * exp(-(xs * xs));
    float h = 0.036 + 0.112 * ridged_fbm1d(x_world * 1.82 + seed_w * 0.37);
    return clamp(0.145 + h * saddle, 0.150, 0.278);
}

float near_ridge_v(float x_world, float seed_w) {
    float xc = x_world * 2.12;
    float channel = 1.0 - 0.94 * exp(-(xc * xc));
    float h = 0.022 + 0.116 * ridged_fbm1d(x_world * 1.34 + 7.3 + seed_w * 0.51);
    return clamp(FJORD_SHORE_V + h * channel, FJORD_SHORE_V, 0.248);
}

vec3 procedural_stars(vec2 dir_xy, float v, float mountain_v, float t_s) {
    float horizon_fade = smoothstep(mountain_v + 0.015, mountain_v + 0.18, v);
    if (horizon_fade <= 0.001) {
        return vec3(0.0);
    }

    vec3 star_col = vec3(0.0);
    for (int layer = 0; layer < 2; layer++) {
        float scale = (layer == 0) ? 42.0 : 78.0;
        vec2 g = dir_xy * scale + vec2(u_seed.w * 0.73 + float(layer) * 19.3, u_seed.w * 0.41);
        vec2 cell = floor(g);
        vec2 f = fract(g) - 0.5;
        float h = hash21(cell + float(layer) * 37.0);
        if (h > 0.915) {
            vec2 off = vec2(hash21(cell + 11.7) - 0.5, hash21(cell + 29.3) - 0.5) * 0.64;
            float d = length(f - off);
            float rad = (layer == 0) ? 0.075 : 0.062;
            float core = 1.0 - smoothstep(0.0, rad, d);
            float tw = 0.55 + 0.45 * sin(t_s * (1.4 + h * 3.6) + h * 62.8318);
            float bright = ((h - 0.915) / 0.085) * tw * ((layer == 0) ? 0.72 : 0.46);
            vec3 tint = mix(vec3(0.74, 0.88, 1.0), vec3(1.0, 0.95, 0.86), hash21(cell + 53.1));
            star_col += tint * core * core * bright;
        }
    }
    return star_col * horizon_fade;
}

vec3 decode_sky_linear(vec3 packed_rgb) {
    vec3 mapped = packed_rgb * packed_rgb;
    return mapped / max(vec3(1.0) - mapped * 0.42, vec3(0.58));
}

vec3 tonemap_and_srgb(vec3 linear_col, float dither) {
    vec3 mapped = linear_col / (vec3(1.0) + linear_col * 0.42);
    vec3 clamped = clamp(mapped, 0.0, 1.0);
    vec3 srgb = pow(max(clamped, vec3(0.00001)), vec3(1.0 / 2.2));
    return clamp(srgb + vec3(dither / 255.0), 0.0, 1.0);
}

void main() {
    vec2 size_px = max(u_rect_px.zw, vec2(1.0));
    vec2 local_px = gl_FragCoord.xy - u_rect_px.xy;
    vec2 half_size = size_px * 0.5;
    vec2 p_box = local_px - half_size;
    float d_box = sd_rounded_box(p_box, half_size, u_radii_px);
    float mask = 1.0 - smoothstep(-0.5, 0.5, d_box);
    if (mask <= 0.001) {
        discard;
    }

    vec2 uv = clamp(local_px / size_px, 0.0, 1.0);
    float eff_aspect = eff_aspect_from_size(size_px);
    float ndc_x = uv.x * 2.0 - 1.0;
    float x_world = (uv.x - 0.5) * eff_aspect;

    float far_v = far_ridge_v(x_world, u_seed.w);
    float near_v = near_ridge_v(x_world, u_seed.w);
    float mtn_top = max(far_v, near_v);

    float jitter = ign(gl_FragCoord.xy);
    vec3 linear_col = vec3(0.0);

    if (uv.y <= FJORD_SHORE_V) {
        // 100% opaque dark Arctic fjord water reflecting Pass 1 volumetric sky texture
        float w = clamp((FJORD_SHORE_V - uv.y) / FJORD_SHORE_V, 0.0, 1.0);
        float rip1 = sin(uv.y * 210.0 + u_time * 2.3 + uv.x * 13.0 + u_seed.x);
        float rip2 = cos(uv.y * 340.0 - u_time * 1.75 - uv.x * 21.0 + u_seed.y);
        float rip = (rip1 * 0.62 + rip2 * 0.38) * (0.008 + 0.026 * w);

        float ref_x_world = x_world + rip * eff_aspect * 1.35;
        float ref_u = clamp(uv.x + rip * 1.35, 0.0, 1.0);
        float ref_v = clamp(FJORD_SHORE_V + (FJORD_SHORE_V - uv.y) * 2.85 + rip * 0.38, FJORD_SHORE_V + 0.01, 0.98);
        float ref_mtn = max(far_ridge_v(ref_x_world, u_seed.w), near_ridge_v(ref_x_world, u_seed.w));

        vec3 water_base = mix(vec3(0.0032, 0.0098, 0.0175), vec3(0.0012, 0.0034, 0.0072), w);
        float sky_open = smoothstep(ref_mtn - 0.012, ref_mtn + 0.035, ref_v);
        if (sky_open > 0.005) {
            float ref_sky_v = clamp((ref_v - FJORD_SHORE_V) / (1.0 - FJORD_SHORE_V), 0.0, 1.0);
            vec4 ref_s = texture(u_sky_tex, vec2(ref_u, ref_sky_v));
            vec3 ref_lin = decode_sky_linear(ref_s.rgb);
            float fresnel = (0.36 + 0.14 * (1.0 - w)) * (0.84 + 0.16 * rip1);
            water_base += ref_lin * fresnel * sky_open;
        }
        // Crisp subtle Arctic shore glint
        float shore_glint = exp(-w * 26.0) * 0.018 * (0.65 + 0.35 * rip1);
        water_base += vec3(0.04, 0.26, 0.22) * shore_glint;
        linear_col = water_base;
    } else if (uv.y <= mtn_top) {
        // 100% opaque layered Lofoten fjord granite mountains (zero aurora bleed through rock!)
        vec3 rock_col;
        if (uv.y <= near_v) {
            float nh = clamp((uv.y - FJORD_SHORE_V) / max(near_v - FJORD_SHORE_V, 0.01), 0.0, 1.0);
            vec3 near_base = vec3(0.0012, 0.0026, 0.0050);
            vec3 near_crest = vec3(0.0028, 0.0064, 0.0110);
            rock_col = mix(near_base, near_crest, nh * nh);
            float rim = 1.0 - smoothstep(0.0, 0.012, near_v - uv.y);
            rock_col += vec3(0.0018, 0.0052, 0.0080) * rim;
        } else {
            float fh = clamp((uv.y - FJORD_SHORE_V) / max(far_v - FJORD_SHORE_V, 0.01), 0.0, 1.0);
            vec3 far_base = vec3(0.0022, 0.0055, 0.0098);
            vec3 far_crest = vec3(0.0050, 0.0128, 0.0205);
            rock_col = mix(far_base, far_crest, fh);
            float rim = 1.0 - smoothstep(0.0, 0.014, far_v - uv.y);
            rock_col += vec3(0.0024, 0.0072, 0.0108) * rim;
        }
        linear_col = rock_col;
    } else {
        // Sample Pass 1 volumetric sky FBO + native-resolution stars & 1px ridge AA
        float sky_v = clamp((uv.y - FJORD_SHORE_V) / (1.0 - FJORD_SHORE_V), 0.0, 1.0);
        vec4 sky_s = texture(u_sky_tex, vec2(uv.x, sky_v));
        vec3 sky_lin = decode_sky_linear(sky_s.rgb);
        vec3 rd = normalize(vec3(ndc_x * eff_aspect * 0.84, (uv.y - FJORD_SHORE_V) * 0.92, 1.0));
        vec3 stars = procedural_stars(rd.xy / max(rd.z, 0.25), uv.y, mtn_top, u_time);
        // Subtle ambient emerald-teal atmospheric horizon scatter from aurora overhead
        float low_glow = exp(-max(uv.y - mtn_top, 0.0) * 6.5) * 0.005 * u_intensity;
        vec3 sky_total = sky_lin + stars * sky_s.a + vec3(0.06, 0.42, 0.34) * low_glow;

        // 1px anti-aliased edge smoothing right at the alpine ridge boundary
        float edge_aa = smoothstep(mtn_top, mtn_top + 0.003, uv.y);
        vec3 edge_rock = (near_v >= far_v)
            ? vec3(0.0028, 0.0064, 0.0110)
            : vec3(0.0050, 0.0128, 0.0205);
        linear_col = mix(edge_rock, sky_total, edge_aa);
    }

    vec3 srgb = tonemap_and_srgb(linear_col, jitter - 0.5);
    f_color = vec4(srgb * mask, mask);
}
"#;

#[inline]
pub(crate) fn seed_params(seed: u64) -> [f32; 4] {
    let h0 = splitmix64(seed ^ 0xA020_2A00_0000_0001);
    let h1 = splitmix64(h0 ^ 0x9E37_79B9_7F4A_7C15);
    let h2 = splitmix64(h1 ^ 0xBF58_476D_1CE4_E5B9);
    let h3 = splitmix64(h2 ^ 0x94D0_49BB_1331_11EB);
    let u = |h: u64| -> f32 { ((h >> 40) as u32) as f32 / ((1u32 << 24) as f32) };
    [
        (u(h0) - 0.5) * 12.0,
        (u(h1) - 0.5) * 12.0,
        u(h2) * TAU,
        u(h3) * 96.0,
    ]
}

#[inline]
fn eff_aspect_from_dims(width: f32, height: f32) -> f32 {
    let raw = (width / height.max(1.0)).clamp(0.75, 3.6);
    mix_f32(raw, (raw * 1.65).sqrt(), 0.42)
}

unsafe fn compile_shader_checked(
    gl: &glow::Context,
    shader_type: u32,
    src: &str,
) -> Result<glow::Shader, String> {
    let shader = gl.create_shader(shader_type)?;
    gl.shader_source(shader, src);
    gl.compile_shader(shader);
    if gl.get_shader_compile_status(shader) {
        Ok(shader)
    } else {
        let log = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        Err(log)
    }
}

unsafe fn compile_program_body_version(
    gl: &glow::Context,
    version_header: &str,
    frag_body: &str,
) -> Result<glow::Program, String> {
    let vert_src = format!("{}\n{}", version_header, VERT_BODY);
    let frag_src = format!("{}\n{}", version_header, frag_body);
    let vert = compile_shader_checked(gl, glow::VERTEX_SHADER, &vert_src)?;
    let frag = match compile_shader_checked(gl, glow::FRAGMENT_SHADER, &frag_src) {
        Ok(f) => f,
        Err(e) => {
            gl.delete_shader(vert);
            return Err(e);
        }
    };
    let program = match gl.create_program() {
        Ok(p) => p,
        Err(e) => {
            gl.delete_shader(vert);
            gl.delete_shader(frag);
            return Err(e);
        }
    };
    gl.attach_shader(program, vert);
    gl.attach_shader(program, frag);
    gl.link_program(program);
    gl.detach_shader(program, vert);
    gl.detach_shader(program, frag);
    gl.delete_shader(vert);
    gl.delete_shader(frag);
    if gl.get_program_link_status(program) {
        Ok(program)
    } else {
        let log = gl.get_program_info_log(program);
        gl.delete_program(program);
        Err(log)
    }
}

unsafe fn compile_program_body(
    gl: &glow::Context,
    frag_body: &str,
) -> Result<(glow::Program, bool), String> {
    compile_program_body_version(gl, "#version 330 core", frag_body)
        .map(|p| (p, true))
        .or_else(|_| {
            compile_program_body_version(gl, "#version 300 es\nprecision highp float;", frag_body)
                .map(|p| (p, true))
        })
        .or_else(|_| compile_program_body_version(gl, "#version 130", frag_body).map(|p| (p, false)))
}

/// Safely destroys all cached OpenGL aurora programs, VAO, pooled FBOs, and textures
/// belonging to `gl` and clears `GL_AURORA_CACHE`.
pub fn destroy_gl_aurora(gl: &eframe::glow::Context) {
    let cached = GL_AURORA_CACHE.with(|c| c.borrow_mut().take());
    if let Some(res) = cached {
        let ctx_id = gl as *const glow::Context as usize;
        if res.gl_ctx_id == ctx_id {
            unsafe {
                for slot in res.sky_slots {
                    if gl.is_framebuffer(slot.fbo) {
                        gl.delete_framebuffer(slot.fbo);
                    }
                    if gl.is_texture(slot.sky_tex) {
                        gl.delete_texture(slot.sky_tex);
                    }
                }
                if let Some(vao) = res.vao {
                    gl.delete_vertex_array(vao);
                }
                if gl.is_program(res.comp_program) {
                    gl.delete_program(res.comp_program);
                }
                if gl.is_program(res.sky_program) {
                    gl.delete_program(res.sky_program);
                }
            }
        }
    }
    let _ = GPU_AURORA_STATUS.compare_exchange(1, 0, Ordering::Relaxed, Ordering::Relaxed);
}

unsafe fn get_or_init_gl_aurora(
    gl: &glow::Context,
    prev_fbo: Option<glow::Framebuffer>,
) -> Option<GlAuroraProgram> {
    let ctx_id = gl as *const glow::Context as usize;
    if let Some(cached) = GL_AURORA_CACHE.with(|c| *c.borrow()) {
        if cached.gl_ctx_id == ctx_id
            && gl.is_program(cached.sky_program)
            && gl.is_program(cached.comp_program)
            && gl.is_framebuffer(cached.sky_slots[0].fbo)
            && cached
                .sky_slots
                .iter()
                .all(|s| gl.is_framebuffer(s.fbo) && gl.is_texture(s.sky_tex))
        {
            return Some(cached);
        }
        GL_AURORA_CACHE.with(|c| {
            *c.borrow_mut() = None;
        });
    }

    let (sky_program, sky_needs_vao) = compile_program_body(gl, SKY_FRAG_BODY).ok()?;
    let (comp_program, comp_needs_vao) = match compile_program_body(gl, COMP_FRAG_BODY) {
        Ok(p) => p,
        Err(_) => {
            gl.delete_program(sky_program);
            return None;
        }
    };
    let vao = gl.create_vertex_array().ok();
    if (sky_needs_vao || comp_needs_vao) && vao.is_none() {
        gl.delete_program(comp_program);
        gl.delete_program(sky_program);
        return None;
    }

    let mut created_slots: Vec<SkyFboSlot> = Vec::with_capacity(SKY_FBO_POOL_SLOTS);
    let cleanup_all = |gl: &glow::Context, slots: &[SkyFboSlot]| unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
        for slot in slots {
            gl.delete_framebuffer(slot.fbo);
            gl.delete_texture(slot.sky_tex);
        }
        if let Some(v) = vao {
            gl.delete_vertex_array(v);
        }
        gl.delete_program(comp_program);
        gl.delete_program(sky_program);
    };

    for _ in 0..SKY_FBO_POOL_SLOTS {
        let sky_tex = match gl.create_texture() {
            Ok(t) => t,
            Err(_) => {
                cleanup_all(gl, &created_slots);
                return None;
            }
        };

        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(sky_tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            AURORA_FBO_W,
            AURORA_FBO_H,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            None,
        );
        gl.bind_texture(glow::TEXTURE_2D, None);

        let fbo = match gl.create_framebuffer() {
            Ok(f) => f,
            Err(_) => {
                gl.delete_texture(sky_tex);
                cleanup_all(gl, &created_slots);
                return None;
            }
        };

        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(sky_tex),
            0,
        );
        let fb_status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
        if fb_status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fbo);
            gl.delete_texture(sky_tex);
            cleanup_all(gl, &created_slots);
            return None;
        }

        created_slots.push(SkyFboSlot {
            fbo,
            sky_tex,
            last_key: None,
            last_used_seq: 0,
        });
    }

    let sky_slots: [SkyFboSlot; SKY_FBO_POOL_SLOTS] = match created_slots.try_into() {
        Ok(arr) => arr,
        Err(_) => return None,
    };

    let res = GlAuroraProgram {
        gl_ctx_id: ctx_id,
        sky_program,
        comp_program,
        vao,
        sky_slots,
        lru_seq: 0,
        u_sky_fbo_size_px: gl.get_uniform_location(sky_program, "u_fbo_size_px"),
        u_sky_eff_aspect: gl.get_uniform_location(sky_program, "u_eff_aspect"),
        u_sky_seed: gl.get_uniform_location(sky_program, "u_seed"),
        u_sky_time: gl.get_uniform_location(sky_program, "u_time"),
        u_sky_intensity: gl.get_uniform_location(sky_program, "u_intensity"),
        u_comp_sky_tex: gl.get_uniform_location(comp_program, "u_sky_tex"),
        u_comp_rect_px: gl.get_uniform_location(comp_program, "u_rect_px"),
        u_comp_radii_px: gl.get_uniform_location(comp_program, "u_radii_px"),
        u_comp_seed: gl.get_uniform_location(comp_program, "u_seed"),
        u_comp_time: gl.get_uniform_location(comp_program, "u_time"),
        u_comp_intensity: gl.get_uniform_location(comp_program, "u_intensity"),
    };
    GL_AURORA_CACHE.with(|c| {
        *c.borrow_mut() = Some(res);
    });
    GPU_AURORA_STATUS.store(1, Ordering::Relaxed);
    release_cpu_aurora_scratch();
    Some(res)
}

/// Paints the real-time GPU GLSL 2-pass 3D volumetric raymarched Nordic Aurora via
/// `egui_glow::CallbackFn` (Pass 1: 4-slot LRU cached `256x144` offscreen volumetric sky FBOs;
/// Pass 2: crisp native-resolution stars, granite mountains, fjord reflection, and rounded SDF).
/// Returns `true` when the GPU callback was emitted, or `false` if GLSL/FBO initialization failed
/// on an unsupported legacy OpenGL driver (allowing seamless fallback to `paint_volumetric_aurora_cpu_texture`).
pub fn paint_volumetric_aurora_gpu(
    painter: &egui::Painter,
    rect: egui::Rect,
    rounding: egui::Rounding,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) -> bool {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return true;
    }
    if GPU_AURORA_STATUS.load(Ordering::Relaxed) == 2 {
        return false;
    }

    let seed_vec = seed_params(seed);
    let safe_time = if time_secs.is_finite() { time_secs } else { 0.0 };
    let time_f32 = (safe_time.rem_euclid(86_400.0)) as f32;
    let intensity = if intensity_mult.is_finite() {
        intensity_mult.clamp(0.0, 1.8)
    } else {
        1.0
    };
    let ctx_clone = painter.ctx().clone();

    let cb = eframe::egui_glow::CallbackFn::new(move |info, glow_painter| {
        let gl = glow_painter.gl();
        let prev_fbo = glow_painter.intermediate_fbo();
        unsafe {
            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            if vp.width_px <= 0 || vp.height_px <= 0 || clip.width_px <= 0 || clip.height_px <= 0 {
                return;
            }

            let Some(mut res) = get_or_init_gl_aurora(gl.as_ref(), prev_fbo) else {
                GPU_AURORA_STATUS.store(2, Ordering::Relaxed);
                ctx_clone.request_repaint();
                return;
            };

            let ppp = info.pixels_per_point.max(0.5);
            let rect_left_px = info.viewport.min.x * ppp;
            let rect_w_px = (info.viewport.width() * ppp).max(1.0);
            let rect_h_px = (info.viewport.height() * ppp).max(1.0);
            let rect_bottom_px = (info.screen_size_px[1] as f32) - info.viewport.max.y * ppp;
            let eff_aspect = eff_aspect_from_dims(rect_w_px, rect_h_px);

            let max_r_px = (rect_w_px * 0.5).min(rect_h_px * 0.5).max(0.0);
            let r_ne = (rounding.ne * ppp).clamp(0.0, max_r_px);
            let r_se = (rounding.se * ppp).clamp(0.0, max_r_px);
            let r_nw = (rounding.nw * ppp).clamp(0.0, max_r_px);
            let r_sw = (rounding.sw * ppp).clamp(0.0, max_r_px);

            if let Some(vao) = res.vao {
                gl.bind_vertex_array(Some(vao));
            }

            // Pass 1: Render 256x144 volumetric sky FBO into LRU slot only on cache miss
            let sky_key = SkyPassCacheKey::from_params(time_f32, seed, eff_aspect, intensity);
            let (slot_idx, is_hit) = res.acquire_sky_slot(sky_key);
            let slot = res.sky_slots[slot_idx];
            GL_AURORA_CACHE.with(|c| {
                if let Some(cached) = c.borrow_mut().as_mut() {
                    if cached.gl_ctx_id == res.gl_ctx_id {
                        cached.lru_seq = res.lru_seq;
                        cached.sky_slots[slot_idx] = slot;
                    }
                }
            });

            if !is_hit {
                gl.disable(glow::SCISSOR_TEST);
                gl.disable(glow::BLEND);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(slot.fbo));
                gl.viewport(0, 0, AURORA_FBO_W, AURORA_FBO_H);

                gl.use_program(Some(res.sky_program));
                gl.uniform_2_f32(
                    res.u_sky_fbo_size_px.as_ref(),
                    AURORA_FBO_W as f32,
                    AURORA_FBO_H as f32,
                );
                gl.uniform_1_f32(res.u_sky_eff_aspect.as_ref(), eff_aspect);
                gl.uniform_4_f32(
                    res.u_sky_seed.as_ref(),
                    seed_vec[0],
                    seed_vec[1],
                    seed_vec[2],
                    seed_vec[3],
                );
                gl.uniform_1_f32(res.u_sky_time.as_ref(), time_f32);
                gl.uniform_1_f32(res.u_sky_intensity.as_ref(), intensity);

                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // Restore egui_glow's active target FBO instead of hardcoded FBO 0
                gl.bind_framebuffer(glow::FRAMEBUFFER, prev_fbo);
                gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
            }

            // Pass 2: Native-resolution composite with explicit scroll/clip scissor & rounded SDF
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );

            gl.use_program(Some(res.comp_program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(slot.sky_tex));
            gl.uniform_1_i32(res.u_comp_sky_tex.as_ref(), 0);
            gl.uniform_4_f32(
                res.u_comp_rect_px.as_ref(),
                rect_left_px,
                rect_bottom_px,
                rect_w_px,
                rect_h_px,
            );
            gl.uniform_4_f32(res.u_comp_radii_px.as_ref(), r_ne, r_se, r_nw, r_sw);
            gl.uniform_4_f32(
                res.u_comp_seed.as_ref(),
                seed_vec[0],
                seed_vec[1],
                seed_vec[2],
                seed_vec[3],
            );
            gl.uniform_1_f32(res.u_comp_time.as_ref(), time_f32);
            gl.uniform_1_f32(res.u_comp_intensity.as_ref(), intensity);

            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_texture(glow::TEXTURE_2D, None);
            // egui_glow::Painter::paint_and_update_textures calls prepare_painting immediately after.
        }
    });

    painter.add(Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(cb),
    }));
    true
}

// ============================================================================
// Pure-Rust CPU 3D Volumetric Aurora Raymarcher (1:1 Mathematical Parity)
// ============================================================================

#[inline]
fn fract_f32(x: f32) -> f32 {
    x - x.floor()
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn mix_vec3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn hash11(p: f32) -> f32 {
    fract_f32((p * 127.1 + 31.7).sin() * 43758.5453123)
}

#[inline]
fn hash21(x: f32, y: f32) -> f32 {
    fract_f32((x * 127.1 + y * 311.7).sin() * 43758.5453123)
}

#[inline]
fn value_noise1d(x: f32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * (3.0 - 2.0 * f);
    mix_f32(hash11(i), hash11(i + 1.0), u)
}

#[inline]
fn ridged_fbm1d(x: f32) -> f32 {
    let mut sum = 0.0_f32;
    let mut amp = 0.54_f32;
    let mut freq = 1.0_f32;
    for _ in 0..4 {
        let n = 1.0 - (value_noise1d(x * freq) * 2.0 - 1.0).abs();
        sum += n * n * amp;
        freq *= 2.13;
        amp *= 0.48;
    }
    sum
}

#[inline]
fn eff_aspect_cpu(width: usize, height: usize) -> f32 {
    let raw = ((width as f32) / (height.max(1) as f32)).clamp(0.75, 3.6);
    mix_f32(raw, (raw * 1.65).sqrt(), 0.42)
}

#[inline]
pub(crate) fn far_ridge_v_cpu(x_world: f32, seed_w: f32) -> f32 {
    let saddle = 1.0 - 0.52 * (-(x_world * 1.85).powi(2)).exp();
    let h = 0.036 + 0.112 * ridged_fbm1d(x_world * 1.82 + seed_w * 0.37);
    (0.145 + h * saddle).clamp(0.150, 0.278)
}

#[inline]
pub(crate) fn near_ridge_v_cpu(x_world: f32, seed_w: f32) -> f32 {
    let channel = 1.0 - 0.94 * (-(x_world * 2.12).powi(2)).exp();
    let h = 0.022 + 0.116 * ridged_fbm1d(x_world * 1.34 + 7.3 + seed_w * 0.51);
    (FJORD_SHORE_V + h * channel).clamp(FJORD_SHORE_V, 0.248)
}

#[inline]
fn tri_wave(x: f32) -> f32 {
    (fract_f32(x) - 0.5).abs().clamp(0.01, 0.49)
}

#[inline]
fn tri2(px: f32, py: f32) -> (f32, f32) {
    let tx = tri_wave(px);
    let ty = tri_wave(py);
    (tx + ty, tri_wave(py + tx))
}

#[inline]
fn tri_noise_2d_cpu(mut px: f32, mut py: f32, drift_c: f32, drift_s: f32) -> f32 {
    let mut z = 1.8_f32;
    let mut z2 = 2.5_f32;
    let mut rz = 0.0_f32;

    let (rs, rc) = (px * 0.06).sin_cos();
    let nx = rc * px - rs * py;
    let ny = rs * px + rc * py;
    px = nx;
    py = ny;

    let mut bpx = px;
    let mut bpy = py;
    for _ in 0..4 {
        let (dgx0, dgy0) = tri2(bpx * 1.85, bpy * 1.85);
        let gx = dgx0 * 0.75;
        let gy = dgy0 * 0.75;
        let dgx = drift_c * gx - drift_s * gy;
        let dgy = drift_s * gx + drift_c * gy;

        px -= dgx / z2;
        py -= dgy / z2;
        bpx *= 1.30;
        bpy *= 1.30;
        z2 *= 0.45;
        z *= 0.42;

        let scale = 1.21 + (rz - 1.0) * 0.02;
        px *= scale;
        py *= scale;

        rz += tri_wave(px + tri_wave(py)) * z;

        let rx = 0.95534 * px - 0.29552 * py;
        let ry = 0.29552 * px + 0.95534 * py;
        px = rx;
        py = ry;
    }

    (1.0 / (rz * 29.0).max(0.05).powf(1.3)).clamp(0.0, 0.55)
}

#[inline]
fn polar_sky_linear_cpu(v: f32) -> [f32; 3] {
    let sky_t = ((v - FJORD_SHORE_V) / (1.0 - FJORD_SHORE_V)).clamp(0.0, 1.0);
    let horizon = [0.0045, 0.0175, 0.0310];
    let mid_sky = [0.0028, 0.0095, 0.0225];
    let zenith = [0.0018, 0.0042, 0.0135];
    let low = mix_vec3(horizon, mid_sky, smoothstep(0.0, 0.45, sky_t));
    mix_vec3(low, zenith, smoothstep(0.35, 1.0, sky_t))
}

#[inline]
fn aurora_macro_bands_cpu(px: f32, pz: f32, t_s: f32, seed_vec: [f32; 4]) -> f32 {
    let z1 = 2.55
        + 0.52 * (px * 0.62 + t_s * 0.20 + seed_vec[0]).sin()
        + 0.22 * (px * 1.18 - t_s * 0.14 + seed_vec[1]).cos();
    let d1 = (pz - z1) * 1.65;
    let cx1 = 0.22 * (t_s * 0.11 + seed_vec[2]).sin();
    let lx1 = (px - cx1) * 0.36;
    let b1 = (-(d1 * d1)).exp() * (-(lx1 * lx1)).exp();

    let z2 = 4.15
        + 0.68 * (px * 0.46 - t_s * 0.15 + seed_vec[1] + 1.65).sin()
        + 0.28 * (px * 0.90 + t_s * 0.11 + seed_vec[0]).cos();
    let d2 = (pz - z2) * 1.40;
    let cx2 = -0.35 + 0.28 * (t_s * 0.09 + seed_vec[0]).cos();
    let lx2 = (px - cx2) * 0.30;
    let b2 = (-(d2 * d2)).exp() * (-(lx2 * lx2)).exp() * 0.52;

    (b1 + b2).clamp(0.0, 1.25)
}

#[inline]
fn march_volumetric_aurora_cpu(
    rd: [f32; 3],
    t_s: f32,
    seed_vec: [f32; 4],
    drift_c: f32,
    drift_s: f32,
    intensity: f32,
    jitter: f32,
    steps: usize,
) -> [f32; 4] {
    let elev = rd[1] / rd[2].max(0.25);
    let elev_window = smoothstep(0.10, 0.24, elev) * (1.0 - smoothstep(0.56, 0.78, elev));
    if rd[1] <= 0.015 || elev_window <= 0.002 {
        return [0.0, 0.0, 0.0, 1.0];
    }

    const RO_Y: f32 = 0.35;
    const COL_ROSE: [f32; 3] = [0.92, 0.18, 0.58];
    const COL_EMERALD: [f32; 3] = [0.03, 0.96, 0.38];
    const COL_MINT: [f32; 3] = [0.65, 1.00, 0.84];
    const COL_TEAL: [f32; 3] = [0.05, 0.62, 0.84];
    const COL_VIOLET: [f32; 3] = [0.44, 0.12, 0.94];

    let mut acc = [0.0_f32; 3];
    let mut trans = 1.0_f32;
    let inv_steps = 1.0 / (steps.max(1) as f32);
    let mut prev_fi = 0.0_f32;
    let inv_rdy = 1.0 / rd[1].max(0.028);

    for i in 0..steps {
        let u_step = (i as f32 + jitter) * inv_steps;
        let fi = u_step.max(0.0001).powf(1.15);
        let dh = (fi - prev_fi).max(inv_steps * 0.5);
        prev_fi = fi;

        let h = mix_f32(0.72, 2.15, fi);
        let t_hit = (h - RO_Y) * inv_rdy;
        let px = rd[0] * t_hit;
        let pz = rd[2] * t_hit;

        let tilt_x = 0.018 * (h - 0.72);
        let tilt_z = -0.024 * (h - 0.72);
        let macro_v = aurora_macro_bands_cpu(px + tilt_x * 3.0, pz + tilt_z * 3.0, t_s, seed_vec);
        if macro_v < 0.015 {
            continue;
        }

        let sx = px * 0.30 + tilt_x + seed_vec[0] * 0.28;
        let sz = pz * 0.30 + tilt_z + seed_vec[1] * 0.28 - t_s * 0.045;

        let n = tri_noise_2d_cpu(sx, sz, drift_c, drift_s);
        let n_crisp = smoothstep(0.048, 0.24, n) * 0.72 + (n - 0.04).max(0.0) * 1.40;

        let vert_env = smoothstep(0.0, 0.12, fi) * (-1.55 * fi).exp();
        let dist_fade = (-0.045 * t_hit).exp();
        let macro_w = smoothstep(0.015, 0.055, macro_v);
        let dens = n_crisp
            * (0.03 * macro_w + 1.05 * (macro_v - 0.015).max(0.0))
            * vert_env
            * dist_fade;

        let mut em = mix_vec3(COL_EMERALD, COL_TEAL, smoothstep(0.18, 0.46, fi));
        em = mix_vec3(em, COL_VIOLET, smoothstep(0.36, 0.78, fi));

        let hot = smoothstep(0.12, 0.32, n);
        em = mix_vec3(em, COL_MINT, hot * (1.0 - smoothstep(0.06, 0.38, fi)) * 0.70);

        let rose_w = (1.0 - smoothstep(0.0, 0.14, fi)) * smoothstep(0.09, 0.26, n);
        em = mix_vec3(em, COL_ROSE, rose_w * 0.58);

        let w_em = dens * dh * 6.0 * elev_window * trans;
        acc[0] += em[0] * w_em;
        acc[1] += em[1] * w_em;
        acc[2] += em[2] * w_em;

        trans *= (-dens * dh * 2.8 * elev_window).exp();
        if trans < 0.025 {
            break;
        }
    }

    [
        acc[0] * intensity,
        acc[1] * intensity,
        acc[2] * intensity,
        trans,
    ]
}

#[inline]
fn procedural_stars_cpu(dir_x: f32, dir_y: f32, v: f32, mtn_top: f32, t_s: f32, seed_w: f32) -> [f32; 3] {
    let horizon_fade = smoothstep(mtn_top + 0.015, mtn_top + 0.18, v);
    if horizon_fade <= 0.001 {
        return [0.0; 3];
    }

    let mut star_col = [0.0_f32; 3];
    for layer in 0..2 {
        let lf = layer as f32;
        let scale = if layer == 0 { 42.0 } else { 78.0 };
        let gx = dir_x * scale + seed_w * 0.73 + lf * 19.3;
        let gy = dir_y * scale + seed_w * 0.41;
        let cx = gx.floor();
        let cy = gy.floor();
        let fx = gx - cx - 0.5;
        let fy = gy - cy - 0.5;

        let h = hash21(cx + lf * 37.0, cy + lf * 37.0);
        if h > 0.915 {
            let ox = (hash21(cx + 11.7, cy + 11.7) - 0.5) * 0.64;
            let oy = (hash21(cx + 29.3, cy + 29.3) - 0.5) * 0.64;
            let dx = fx - ox;
            let dy = fy - oy;
            let d = (dx * dx + dy * dy).sqrt();
            let rad = if layer == 0 { 0.082 } else { 0.068 };
            let core = 1.0 - smoothstep(0.0, rad, d);
            if core > 0.0 {
                let tw = 0.55 + 0.45 * (t_s * (1.4 + h * 3.6) + h * 62.8318).sin();
                let bright = ((h - 0.915) / 0.085) * tw * (if layer == 0 { 0.72 } else { 0.46 });
                let tint = mix_vec3([0.74, 0.88, 1.0], [1.0, 0.95, 0.86], hash21(cx + 53.1, cy + 53.1));
                let c2 = core * core * bright;
                star_col[0] += tint[0] * c2;
                star_col[1] += tint[1] * c2;
                star_col[2] += tint[2] * c2;
            }
        }
    }
    [
        star_col[0] * horizon_fade,
        star_col[1] * horizon_fade,
        star_col[2] * horizon_fade,
    ]
}

/// Sqrt-indexed 1024-entry sRGB gamma LUT (`mapped = (i / 1023)^2`) eliminating per-pixel `powf`
/// while preserving sub-LSB accuracy even in dark polar sky and granite shadow gradients.
static SRGB_TONEMAP_LUT: OnceLock<[u8; 1024]> = OnceLock::new();

#[inline]
fn srgb_tonemap_lut() -> &'static [u8; 1024] {
    SRGB_TONEMAP_LUT.get_or_init(|| {
        let mut lut = [0u8; 1024];
        for (i, slot) in lut.iter_mut().enumerate() {
            let u = i as f32 / 1023.0;
            let mapped = u * u;
            let srgb = mapped.max(0.00001).powf(1.0 / 2.2);
            *slot = (srgb * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        lut
    })
}

#[inline]
fn tonemap_to_srgb_u8_with_lut(linear_col: [f32; 3], lut: &[u8; 1024]) -> [u8; 3] {
    let conv = |c: f32| -> u8 {
        let pos = c.max(0.0);
        let mapped = (pos / (1.0 + pos * 0.42)).clamp(0.0, 1.0);
        let idx = ((mapped.sqrt() * 1023.0 + 0.5) as usize).min(1023);
        lut[idx]
    };
    [conv(linear_col[0]), conv(linear_col[1]), conv(linear_col[2])]
}

#[inline]
#[allow(dead_code)]
fn tonemap_to_srgb_u8(linear_col: [f32; 3]) -> [u8; 3] {
    tonemap_to_srgb_u8_with_lut(linear_col, srgb_tonemap_lut())
}

struct AuroraCpuScratch {
    low_sky: Vec<[f32; 4]>,
    tmp: Vec<[f32; 4]>,
    far_col_v: Vec<f32>,
    near_col_v: Vec<f32>,
    rgba_scratch: Vec<u8>,
}

impl AuroraCpuScratch {
    const fn new() -> Self {
        Self {
            low_sky: Vec::new(),
            tmp: Vec::new(),
            far_col_v: Vec::new(),
            near_col_v: Vec::new(),
            rgba_scratch: Vec::new(),
        }
    }
}

thread_local! {
    static AURORA_CPU_SCRATCH: RefCell<AuroraCpuScratch> = const {
        RefCell::new(AuroraCpuScratch::new())
    };
}

/// Releases thread-local CPU volumetric aurora scratch buffers back to 0 capacity once GPU
/// aurora rendering is active.
pub fn release_cpu_aurora_scratch() {
    AURORA_CPU_SCRATCH.with(|cell| {
        let mut s = cell.borrow_mut();
        s.low_sky.clear();
        s.low_sky.shrink_to_fit();
        s.tmp.clear();
        s.tmp.shrink_to_fit();
        s.far_col_v.clear();
        s.far_col_v.shrink_to_fit();
        s.near_col_v.clear();
        s.near_col_v.shrink_to_fit();
        s.rgba_scratch.clear();
        s.rgba_scratch.shrink_to_fit();
    });
}

#[inline]
fn sample_bilinear_rgba4(
    buf: &[[f32; 4]],
    bw: usize,
    bh: usize,
    fx: f32,
    fy: f32,
) -> [f32; 4] {
    let x = fx.clamp(0.0, (bw - 1) as f32);
    let y = fy.clamp(0.0, (bh - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(bw - 1);
    let y1 = (y0 + 1).min(bh - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;

    let c00 = buf[y0 * bw + x0];
    let c10 = buf[y0 * bw + x1];
    let c01 = buf[y1 * bw + x0];
    let c11 = buf[y1 * bw + x1];

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    [
        c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
        c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
        c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
        c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11,
    ]
}

#[inline]
fn smooth_volumetric_sky_buffer(buf: &mut [[f32; 4]], tmp: &mut Vec<[f32; 4]>, w: usize, h: usize) {
    if w < 3 || h < 3 {
        return;
    }
    let len = w * h;
    if tmp.len() != len {
        tmp.resize(len, [0.0_f32; 4]);
    }
    for y in 0..h {
        let row = y * w;
        tmp[row] = buf[row];
        tmp[row + w - 1] = buf[row + w - 1];
        for x in 1..(w - 1) {
            let a = buf[row + x - 1];
            let b = buf[row + x];
            let c = buf[row + x + 1];
            tmp[row + x] = [
                0.25 * a[0] + 0.50 * b[0] + 0.25 * c[0],
                0.25 * a[1] + 0.50 * b[1] + 0.25 * c[1],
                0.25 * a[2] + 0.50 * b[2] + 0.25 * c[2],
                0.25 * a[3] + 0.50 * b[3] + 0.25 * c[3],
            ];
        }
    }
    for x in 0..w {
        buf[x] = tmp[x];
        buf[(h - 1) * w + x] = tmp[(h - 1) * w + x];
    }
    for y in 1..(h - 1) {
        let r0 = (y - 1) * w;
        let r1 = y * w;
        let r2 = (y + 1) * w;
        for x in 0..w {
            let a = tmp[r0 + x];
            let b = tmp[r1 + x];
            let c = tmp[r2 + x];
            buf[r1 + x] = [
                0.25 * a[0] + 0.50 * b[0] + 0.25 * c[0],
                0.25 * a[1] + 0.50 * b[1] + 0.25 * c[1],
                0.25 * a[2] + 0.50 * b[2] + 0.25 * c[2],
                0.25 * a[3] + 0.50 * b[3] + 0.25 * c[3],
            ];
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_volumetric_aurora_with_scratch(
    low_sky: &mut Vec<[f32; 4]>,
    tmp: &mut Vec<[f32; 4]>,
    far_col_v: &mut Vec<f32>,
    near_col_v: &mut Vec<f32>,
    width: usize,
    height: usize,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
    out_rgba: &mut Vec<u8>,
) {
    if width == 0 || height == 0 {
        out_rgba.clear();
        return;
    }

    let Some(out_len) = width.checked_mul(height).and_then(|p| p.checked_mul(4)) else {
        out_rgba.clear();
        return;
    };

    let safe_time = if time_secs.is_finite() { time_secs } else { 0.0 };
    let t_s = (safe_time.rem_euclid(86_400.0)) as f32;
    let seed_vec = seed_params(seed);
    let intensity = if intensity_mult.is_finite() {
        intensity_mult.clamp(0.0, 1.8)
    } else {
        1.0
    };
    let (drift_s, drift_c) = (t_s * 0.075 + seed_vec[2] * 0.25).sin_cos();
    let eff_aspect = eff_aspect_cpu(width, height);

    let raw_aspect = (width as f32 / height as f32).clamp(0.5, 4.0);
    let (sim_w, sim_h) = if width <= 192 && height <= 112 {
        (width, height)
    } else if raw_aspect >= 1.6 {
        let sw = width.min(192);
        let sh = ((sw as f32) / raw_aspect).round().clamp(20.0, 112.0) as usize;
        (sw, sh.min(height))
    } else {
        let sh = height.min(112);
        let sw = ((sh as f32) * raw_aspect).round().clamp(20.0, 192.0) as usize;
        (sw.min(width), sh)
    };

    // Smooth 3D volumetric raymarch sky buffer (reused across frames with zero heap churn)
    let sim_len = sim_w * sim_h;
    if low_sky.len() != sim_len {
        low_sky.resize(sim_len, [0.0_f32; 4]);
    }

    let inv_sim_w = 1.0 / (sim_w as f32);
    let inv_sim_h = 1.0 / (sim_h as f32);

    for sy in 0..sim_h {
        let v = 1.0 - (sy as f32 + 0.5) * inv_sim_h;
        let v_clamped = v.max(FJORD_SHORE_V + 0.012);
        let ry = (v_clamped - FJORD_SHORE_V) * 0.92;
        let sky = polar_sky_linear_cpu(v_clamped);
        let row_off = sy * sim_w;

        for sx in 0..sim_w {
            let u = (sx as f32 + 0.5) * inv_sim_w;
            let ndc_x = u * 2.0 - 1.0;
            let rx = ndc_x * eff_aspect * 0.84;
            let inv_len = 1.0 / (rx * rx + ry * ry + 1.0).sqrt();
            let rd = [rx * inv_len, ry * inv_len, inv_len];
            let aur = march_volumetric_aurora_cpu(
                rd,
                t_s,
                seed_vec,
                drift_c,
                drift_s,
                intensity,
                0.5,
                AURORA_VOLUMETRIC_STEPS,
            );
            low_sky[row_off + sx] = [
                sky[0] + aur[0],
                sky[1] + aur[1],
                sky[2] + aur[2],
                aur[3],
            ];
        }
    }

    // Two gentle 3x3 tent passes fuse adjacent volumetric altitude steps into photographic plasma
    smooth_volumetric_sky_buffer(low_sky, tmp, sim_w, sim_h);
    smooth_volumetric_sky_buffer(low_sky, tmp, sim_w, sim_h);

    // Precompute exact native-resolution Lofoten mountain ridges once per output column
    let inv_w = 1.0 / (width as f32);
    let inv_h = 1.0 / (height as f32);
    far_col_v.clear();
    near_col_v.clear();
    far_col_v.reserve(width);
    near_col_v.reserve(width);
    for x in 0..width {
        let u = (x as f32 + 0.5) * inv_w;
        let x_world = (u - 0.5) * eff_aspect;
        far_col_v.push(far_ridge_v_cpu(x_world, seed_vec[3]));
        near_col_v.push(near_ridge_v_cpu(x_world, seed_vec[3]));
    }

    if out_rgba.len() != out_len {
        out_rgba.resize(out_len, 0);
    }
    let srgb_lut = srgb_tonemap_lut();
    for y in 0..height {
        let v = 1.0 - (y as f32 + 0.5) * inv_h;
        let fy_sky = ((y as f32 + 0.5) * inv_h) * (sim_h as f32) - 0.5;
        let w_norm = ((FJORD_SHORE_V - v) / FJORD_SHORE_V).clamp(0.0, 1.0);
        let row_base = y * width * 4;

        for x in 0..width {
            let u = (x as f32 + 0.5) * inv_w;
            let fx = u * (sim_w as f32) - 0.5;
            let far_v = far_col_v[x];
            let near_v = near_col_v[x];
            let mtn_top = far_v.max(near_v);

            let linear_col = if v <= FJORD_SHORE_V {
                // Silky native-resolution Arctic fjord water reflecting mirrored volumetric sky
                let rip1 = (v * 185.0 + t_s * 2.2 + u * 11.0 + seed_vec[0]).sin();
                let rip2 = (v * 290.0 - t_s * 1.65 - u * 19.0 + seed_vec[1]).cos();
                let rip_u = (rip1 * 0.62 + rip2 * 0.38) * (0.005 + 0.018 * w_norm);
                let ref_u = (u + rip_u).clamp(0.0, 1.0);
                let ref_v = (FJORD_SHORE_V + (FJORD_SHORE_V - v) * 2.75 + rip_u * 0.35)
                    .clamp(FJORD_SHORE_V + 0.012, 0.985);
                let ref_col = ((ref_u * (width as f32)).floor() as usize).min(width - 1);
                let ref_mtn = far_col_v[ref_col].max(near_col_v[ref_col]);
                let sky_open = smoothstep(ref_mtn - 0.010, ref_mtn + 0.032, ref_v);

                let mut water_col = mix_vec3(
                    [0.0032, 0.0098, 0.0175],
                    [0.0012, 0.0034, 0.0072],
                    w_norm,
                );
                if sky_open > 0.005 {
                    let ref_fx = ref_u * (sim_w as f32) - 0.5;
                    let ref_fy = (1.0 - ref_v) * (sim_h as f32) - 0.5;
                    let s = sample_bilinear_rgba4(low_sky, sim_w, sim_h, ref_fx, ref_fy);
                    let fresnel = (0.34 + 0.14 * (1.0 - w_norm)) * (0.86 + 0.14 * rip1);
                    water_col[0] += s[0] * fresnel * sky_open;
                    water_col[1] += s[1] * fresnel * sky_open;
                    water_col[2] += s[2] * fresnel * sky_open;
                }
                let shore_glint = (-w_norm * 26.0).exp() * 0.018 * (0.65 + 0.35 * rip1);
                water_col[0] += 0.04 * shore_glint;
                water_col[1] += 0.26 * shore_glint;
                water_col[2] += 0.22 * shore_glint;
                water_col
            } else if v <= mtn_top {
                // 100% opaque dark Lofoten alpine rock - zero bright green aurora bleed
                if v <= near_v {
                    let nh = ((v - FJORD_SHORE_V) / (near_v - FJORD_SHORE_V).max(0.01)).clamp(0.0, 1.0);
                    let mut rc = mix_vec3([0.0012, 0.0026, 0.0050], [0.0028, 0.0064, 0.0110], nh * nh);
                    let rim = 1.0 - smoothstep(0.0, 0.012, near_v - v);
                    rc[0] += 0.0018 * rim;
                    rc[1] += 0.0052 * rim;
                    rc[2] += 0.0080 * rim;
                    rc
                } else {
                    let fh = ((v - FJORD_SHORE_V) / (far_v - FJORD_SHORE_V).max(0.01)).clamp(0.0, 1.0);
                    let mut rc = mix_vec3([0.0022, 0.0055, 0.0098], [0.0050, 0.0128, 0.0205], fh);
                    let rim = 1.0 - smoothstep(0.0, 0.014, far_v - v);
                    rc[0] += 0.0024 * rim;
                    rc[1] += 0.0072 * rim;
                    rc[2] += 0.0108 * rim;
                    rc
                }
            } else {
                let s = sample_bilinear_rgba4(low_sky, sim_w, sim_h, fx, fy_sky);
                let ndc_x = u * 2.0 - 1.0;
                let dir_x = ndc_x * eff_aspect * 0.84;
                let dir_y = (v - FJORD_SHORE_V) * 0.92;
                let stars = procedural_stars_cpu(dir_x, dir_y, v, mtn_top, t_s, seed_vec[3]);
                let low_glow = (-(v - mtn_top).max(0.0) * 6.5).exp() * 0.005 * intensity;
                let sky_tot = [
                    s[0] + stars[0] * s[3] + 0.06 * low_glow,
                    s[1] + stars[1] * s[3] + 0.42 * low_glow,
                    s[2] + stars[2] * s[3] + 0.34 * low_glow,
                ];
                let edge_aa = smoothstep(mtn_top, mtn_top + 0.003, v);
                let edge_rock = if near_v >= far_v {
                    [0.0028, 0.0064, 0.0110]
                } else {
                    [0.0050, 0.0128, 0.0205]
                };
                mix_vec3(edge_rock, sky_tot, edge_aa)
            };

            let rgb = tonemap_to_srgb_u8_with_lut(linear_col, srgb_lut);
            let idx = row_base + x * 4;
            out_rgba[idx] = rgb[0];
            out_rgba[idx + 1] = rgb[1];
            out_rgba[idx + 2] = rgb[2];
            out_rgba[idx + 3] = 255;
        }
    }
}

#[allow(dead_code)]
fn render_volumetric_aurora_into(
    width: usize,
    height: usize,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
    out_rgba: &mut Vec<u8>,
) {
    AURORA_CPU_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let s = &mut *scratch;
        render_volumetric_aurora_with_scratch(
            &mut s.low_sky,
            &mut s.tmp,
            &mut s.far_col_v,
            &mut s.near_col_v,
            width,
            height,
            time_secs,
            seed,
            intensity_mult,
            out_rgba,
        );
    });
}

/// Renders the full 3D volumetric raymarched Nordic Aurora + Lofoten Fjord scene into a straight
/// RGBA8 pixel buffer (`width * height * 4` bytes, top-to-bottom rows, 100% opaque `a = 255`).
/// Raymarches internally at `<= 192x112` with smooth volumetric filtering (zero checkerboard jitter),
/// then composites native-resolution opaque alpine silhouettes, twinkling polar stars, and silky
/// native-resolution horizontal fjord water reflections.
#[allow(dead_code)]
pub fn render_volumetric_aurora_rgba(
    width: usize,
    height: usize,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let Some(cap) = width.checked_mul(height).and_then(|p| p.checked_mul(4)) else {
        return Vec::new();
    };
    let mut rgba = Vec::with_capacity(cap);
    render_volumetric_aurora_into(width, height, time_secs, seed, intensity_mult, &mut rgba);
    rgba
}

/// Composites the CPU 3D volumetric raymarched aurora directly into a premultiplied BGRA8 buffer
/// (such as the Win32 layered Server HUD), strictly masking every pixel by existing `dst_bgra[i + 3]`
/// alpha (Porter-Duff `SRC_ATOP`) so zero pixels ever bleed outside rounded window corners.
/// Reuses thread-local scratch buffers for zero per-frame heap allocations.
pub fn composite_volumetric_aurora_into_bgra(
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let pixel_count = phys_w.saturating_mul(phys_h);
    let byte_len = pixel_count.saturating_mul(4);
    if pixel_count == 0 || dst_bgra.len() < byte_len {
        return;
    }

    AURORA_CPU_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let s = &mut *scratch;
        render_volumetric_aurora_with_scratch(
            &mut s.low_sky,
            &mut s.tmp,
            &mut s.far_col_v,
            &mut s.near_col_v,
            phys_w,
            phys_h,
            time_secs,
            seed,
            intensity_mult,
            &mut s.rgba_scratch,
        );
        if s.rgba_scratch.len() < byte_len {
            return;
        }
        let rgba = &s.rgba_scratch[..byte_len];
        for i in 0..pixel_count {
            let base = i * 4;
            let dst_a = dst_bgra[base + 3];
            if dst_a == 0 {
                continue;
            }
            // SRC_ATOP with opaque source (`src_a = 1.0`): premultiply aurora RGB by existing `dst_a`
            let a_u16 = dst_a as u16;
            let r_pre = ((rgba[base] as u16 * a_u16 + 127) / 255).min(a_u16) as u8;
            let g_pre = ((rgba[base + 1] as u16 * a_u16 + 127) / 255).min(a_u16) as u8;
            let b_pre = ((rgba[base + 2] as u16 * a_u16 + 127) / 255).min(a_u16) as u8;
            dst_bgra[base] = b_pre;
            dst_bgra[base + 1] = g_pre;
            dst_bgra[base + 2] = r_pre;
        }
    });
}

#[derive(Clone, PartialEq, Eq)]
struct AuroraTexKey {
    w: usize,
    h: usize,
    seed: u64,
    time_ms: i64,
    intensity_bits: u32,
}

#[derive(Clone)]
struct CpuAuroraTexEntry {
    key: AuroraTexKey,
    last_used_seq: u64,
    handle: TextureHandle,
}

#[derive(Clone, Default)]
struct CpuAuroraTexCache {
    seq: u64,
    entries: HashMap<(String, usize, usize, u64), CpuAuroraTexEntry>,
}

/// Clips a convex textured polygon `(Pos2, Pos2 /*uv*/)` against a clockwise rounded-rect hull.
fn clip_textured_poly(poly: &[(Pos2, Pos2)], clip_poly: &[Pos2]) -> Vec<(Pos2, Pos2)> {
    let mut current: Vec<(Pos2, Pos2)> = poly.to_vec();
    let mut next: Vec<(Pos2, Pos2)> = Vec::with_capacity(32);
    let edge_count = clip_poly.len();

    for e_idx in 0..edge_count {
        if current.len() < 3 {
            return Vec::new();
        }
        let ea = clip_poly[e_idx];
        let eb = clip_poly[(e_idx + 1) % edge_count];
        let ex = eb.x - ea.x;
        let ey = eb.y - ea.y;

        next.clear();
        let len = current.len();
        let mut prev = current[len - 1];
        let mut prev_dist = ex * (prev.0.y - ea.y) - ey * (prev.0.x - ea.x);

        for &curr in &current {
            let curr_dist = ex * (curr.0.y - ea.y) - ey * (curr.0.x - ea.x);
            let prev_in = prev_dist >= 0.0;
            let curr_in = curr_dist >= 0.0;

            let intersect = |a: (Pos2, Pos2), b: (Pos2, Pos2), da: f32, db: f32| -> Option<(Pos2, Pos2)> {
                let denom = da - db;
                if denom.abs() <= 1e-6 {
                    return None;
                }
                let t = (da / denom).clamp(0.0, 1.0);
                let pos = Pos2::new(a.0.x + (b.0.x - a.0.x) * t, a.0.y + (b.0.y - a.0.y) * t);
                let uv = Pos2::new(a.1.x + (b.1.x - a.1.x) * t, a.1.y + (b.1.y - a.1.y) * t);
                Some((pos, uv))
            };

            if curr_in {
                if !prev_in {
                    if let Some(ip) = intersect(prev, curr, prev_dist, curr_dist) {
                        next.push(ip);
                    }
                }
                next.push(curr);
            } else if prev_in {
                if let Some(ip) = intersect(prev, curr, prev_dist, curr_dist) {
                    next.push(ip);
                }
            }
            prev = curr;
            prev_dist = curr_dist;
        }
        std::mem::swap(&mut current, &mut next);
    }
    current
}

/// Uploads a compact `<= 160x118` CPU-raymarched 3D volumetric aurora `egui::ColorImage` texture
/// and draws it rounded-clipped via Sutherland-Hodgman so software-rendered proof tests and legacy
/// OpenGL fallbacks display the exact true 3D volumetric raymarched aurora with zero corner bleed.
pub fn paint_volumetric_aurora_cpu_texture(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
    cache_tag: &str,
) {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return;
    }

    let aspect = (rect.width() / rect.height()).clamp(0.5, 4.0);
    let (tex_w, tex_h) = if aspect >= (160.0 / 118.0) {
        let tw = 160usize;
        let th = ((tw as f32) / aspect).round().clamp(32.0, 118.0) as usize;
        (tw, th)
    } else {
        let th = 118usize;
        let tw = ((th as f32) * aspect).round().clamp(32.0, 160.0) as usize;
        (tw, th)
    };

    let clean_intensity = if intensity_mult.is_finite() {
        intensity_mult.clamp(0.0, 1.8)
    } else {
        1.0
    };
    let safe_time = if time_secs.is_finite() { time_secs } else { 0.0 };
    let key = AuroraTexKey {
        w: tex_w,
        h: tex_h,
        seed,
        time_ms: (safe_time.rem_euclid(86_400.0) * 24.0).floor() as i64,
        intensity_bits: clean_intensity.to_bits(),
    };
    let slot_key = (cache_tag.to_string(), tex_w, tex_h, seed);

    let cache_id = egui::Id::new(AURORA_CPU_TEX_CACHE_ID);
    let existing = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<CpuAuroraTexCache>(cache_id);
        cache.seq = cache.seq.wrapping_add(1);
        let seq = cache.seq;
        if let Some(entry) = cache.entries.get_mut(&slot_key) {
            entry.last_used_seq = seq;
            Some((entry.key == key, entry.handle.clone()))
        } else {
            None
        }
    });

    let render_color_image = || -> egui::ColorImage {
        AURORA_CPU_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let s = &mut *scratch;
            render_volumetric_aurora_with_scratch(
                &mut s.low_sky,
                &mut s.tmp,
                &mut s.far_col_v,
                &mut s.near_col_v,
                tex_w,
                tex_h,
                safe_time,
                seed,
                clean_intensity,
                &mut s.rgba_scratch,
            );
            egui::ColorImage::from_rgba_unmultiplied([tex_w, tex_h], &s.rgba_scratch)
        })
    };

    let tex_handle = match existing {
        Some((true, handle)) => handle,
        Some((false, mut handle)) => {
            let img = render_color_image();
            handle.set(img, TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<CpuAuroraTexCache>(cache_id);
                if let Some(entry) = cache.entries.get_mut(&slot_key) {
                    entry.key = key;
                    entry.handle = handle.clone();
                }
            });
            handle
        }
        None => {
            let img = render_color_image();
            let tex_name = format!("aurora_volumetric_{}_{}x{}_{:016x}", cache_tag, tex_w, tex_h, seed);
            let handle = ctx.load_texture(tex_name, img, TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<CpuAuroraTexCache>(cache_id);
                cache.seq = cache.seq.wrapping_add(1);
                let seq = cache.seq;
                while cache.entries.len() >= MAX_CPU_AURORA_TEXTURES {
                    if let Some(oldest_k) = cache
                        .entries
                        .iter()
                        .min_by_key(|(_, e)| e.last_used_seq)
                        .map(|(k, _)| k.clone())
                    {
                        cache.entries.remove(&oldest_k);
                    } else {
                        break;
                    }
                }
                cache.entries.insert(
                    slot_key,
                    CpuAuroraTexEntry {
                        key,
                        last_used_seq: seq,
                        handle: handle.clone(),
                    },
                );
            });
            handle
        }
    };

    let clip_poly = build_rounded_rect_clip_poly(rect, rounding);
    if clip_poly.len() < 3 {
        return;
    }

    let src_poly = [
        (rect.left_top(), Pos2::new(0.0, 0.0)),
        (rect.right_top(), Pos2::new(1.0, 0.0)),
        (rect.right_bottom(), Pos2::new(1.0, 1.0)),
        (rect.left_bottom(), Pos2::new(0.0, 1.0)),
    ];
    let clipped = clip_textured_poly(&src_poly, &clip_poly);
    if clipped.len() >= 3 {
        let mut mesh = Mesh::with_texture(tex_handle.id());
        for &(pos, uv) in &clipped {
            mesh.vertices.push(Vertex {
                pos,
                uv,
                color: Color32::WHITE,
            });
        }
        for i in 1..(clipped.len() - 1) {
            mesh.indices.push(0);
            mesh.indices.push(i as u32);
            mesh.indices.push(i as u32 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiTheme;
    use crate::ui::themes::default_seed_for_theme;

    #[test]
    fn test_cpu_volumetric_aurora_determinism_seed_variation_and_animation() {
        let seed_a = default_seed_for_theme(UiTheme::NordicAurora);
        let seed_b = splitmix64(seed_a ^ 0x1234_5678_9ABC_DEF0);

        let a1 = render_volumetric_aurora_rgba(128, 96, 3.25, seed_a, 1.0);
        let a2 = render_volumetric_aurora_rgba(128, 96, 3.25, seed_a, 1.0);
        assert_eq!(a1.len(), 128 * 96 * 4);
        assert_eq!(a1, a2, "Volumetric CPU raymarcher must be bit-deterministic");

        let b1 = render_volumetric_aurora_rgba(128, 96, 3.25, seed_b, 1.0);
        let diff_seed = a1
            .chunks_exact(4)
            .zip(b1.chunks_exact(4))
            .filter(|(p, q)| {
                (p[0] as i32 - q[0] as i32).abs()
                    + (p[1] as i32 - q[1] as i32).abs()
                    + (p[2] as i32 - q[2] as i32).abs()
                    > 6
            })
            .count();
        assert!(
            diff_seed > 200,
            "Distinct seeds must visibly alter aurora formation (changed={})",
            diff_seed
        );

        let a_later = render_volumetric_aurora_rgba(128, 96, 5.75, seed_a, 1.0);
        let diff_time = a1
            .chunks_exact(4)
            .zip(a_later.chunks_exact(4))
            .filter(|(p, q)| {
                (p[0] as i32 - q[0] as i32).abs()
                    + (p[1] as i32 - q[1] as i32).abs()
                    + (p[2] as i32 - q[2] as i32).abs()
                    > 4
            })
            .count();
        assert!(
            diff_time > 200,
            "Volumetric aurora must animate cleanly over time (changed={})",
            diff_time
        );

        // Verify visible glowing emerald/teal aurora sky emission exists above the ridges
        let bright_aurora_px = a1
            .chunks_exact(4)
            .take(128 * 68)
            .filter(|p| p[1] >= 110 && p[1] > p[0] + 18)
            .count();
        assert!(
            bright_aurora_px > 120,
            "Expected luminous 557.7nm emerald aurora pixels in upper sky, found {}",
            bright_aurora_px
        );
    }

    #[test]
    fn test_cpu_volumetric_mountains_and_fjord_are_opaque_with_zero_green_bleed_across_aspects() {
        let seed = default_seed_for_theme(UiTheme::NordicAurora);
        let seed_w = seed_params(seed)[3];

        // Cover main window, preview card, 16:9 widescreen, and ultra-wide Server HUD aspect ratios
        for &(w, h) in &[(195, 145), (175, 90), (240, 135), (270, 89)] {
            let rgba = render_volumetric_aurora_rgba(w, h, 4.1, seed, 1.0);
            let eff_aspect = eff_aspect_cpu(w, h);
            let mut rock_checked = 0usize;
            let mut water_checked = 0usize;

            for y in 0..h {
                let v = 1.0 - (y as f32 + 0.5) / (h as f32);
                for x in 0..w {
                    let idx = (y * w + x) * 4;
                    let r = rgba[idx];
                    let g = rgba[idx + 1];
                    let b = rgba[idx + 2];
                    let a = rgba[idx + 3];
                    assert_eq!(a, 255, "Every pixel in volumetric frame must be opaque");

                    let u = (x as f32 + 0.5) / (w as f32);
                    let x_world = (u - 0.5) * eff_aspect;
                    let mtn_top = far_ridge_v_cpu(x_world, seed_w)
                        .max(near_ridge_v_cpu(x_world, seed_w));

                    if v <= FJORD_SHORE_V {
                        water_checked += 1;
                    } else if v < mtn_top - 0.004 {
                        rock_checked += 1;
                        assert!(
                            g <= 56 && r <= 40 && b <= 72,
                            "Bright aurora leaked into rock at ({}, {}) in {}x{}: rgb=({},{},{})",
                            x,
                            y,
                            w,
                            h,
                            r,
                            g,
                            b
                        );
                    }
                }
            }
            assert!(rock_checked > 50, "Expected opaque mountain pixels in {}x{}", w, h);
            assert!(water_checked > 50, "Expected opaque fjord water pixels in {}x{}", w, h);
        }
    }

    #[test]
    fn test_composite_volumetric_aurora_into_bgra_strictly_respects_rounded_alpha_mask() {
        let w = 120usize;
        let h = 60usize;
        let mut bgra = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                // Simulate rounded-corner alpha mask: 4 corners transparent, interior alpha 236
                let in_corner = (x < 8 && y < 8)
                    || (x >= w - 8 && y < 8)
                    || (x < 8 && y >= h - 8)
                    || (x >= w - 8 && y >= h - 8);
                if !in_corner {
                    bgra[idx] = 20;
                    bgra[idx + 1] = 16;
                    bgra[idx + 2] = 10;
                    bgra[idx + 3] = 236;
                }
            }
        }

        composite_volumetric_aurora_into_bgra(&mut bgra, w, h, 2.4, 0xA020_2A00_6606_0006, 1.0);

        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let (b, g, r, a) = (bgra[idx], bgra[idx + 1], bgra[idx + 2], bgra[idx + 3]);
                let in_corner = (x < 8 && y < 8)
                    || (x >= w - 8 && y < 8)
                    || (x < 8 && y >= h - 8)
                    || (x >= w - 8 && y >= h - 8);
                if in_corner {
                    assert_eq!((b, g, r, a), (0, 0, 0, 0), "Corner bleed at ({}, {})", x, y);
                } else {
                    assert_eq!(a, 236, "Interior mask alpha must be preserved");
                    assert!(
                        b <= a && g <= a && r <= a,
                        "Invalid premultiplied BGRA ({},{},{},{}) at ({},{})",
                        b,
                        g,
                        r,
                        a,
                        x,
                        y
                    );
                }
            }
        }
    }

    #[test]
    fn test_cpu_texture_rounded_clip_never_bleeds_outside_corners() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(350.0, 179.0));
        let radius = 10.0_f32;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_volumetric_aurora_cpu_texture(
                    ctx,
                    &painter,
                    rect,
                    Rounding::same(radius),
                    1.5,
                    0xA020_2A00_6606_0006,
                    1.0,
                    "test_preview",
                );
            },
        );
        let clipped = ctx.tessellate(out.shapes, 1.0);
        let mut vert_count = 0usize;
        for cp in clipped {
            if let egui::epaint::Primitive::Mesh(mesh) = cp.primitive {
                for v in &mesh.vertices {
                    vert_count += 1;
                    let half = rect.size() * 0.5;
                    let c = rect.center();
                    let q = egui::vec2(
                        (v.pos.x - c.x).abs() - (half.x - radius),
                        (v.pos.y - c.y).abs() - (half.y - radius),
                    );
                    let sdf = egui::vec2(q.x.max(0.0), q.y.max(0.0)).length()
                        + q.x.max(q.y).min(0.0)
                        - radius;
                    assert!(sdf <= 0.15, "Textured aurora corner bleed: sdf={:.3}", sdf);
                }
            }
        }
        assert!(vert_count >= 8, "Expected rounded-clipped aurora textured mesh");
    }

    #[test]
    fn test_srgb_tonemap_lut_matches_exact_powf_and_reuses_thread_local_scratch() {
        for i in 0..=4000 {
            let c = (i as f32) * 0.0025;
            let mapped = (c / (1.0 + c * 0.42)).clamp(0.0, 1.0);
            let exact = (mapped.max(0.00001).powf(1.0 / 2.2) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            let fast = tonemap_to_srgb_u8([c, c, c])[0];
            assert!(
                fast.abs_diff(exact) <= 1,
                "LUT drift > 1 LSB at linear={:.5}: fast={}, exact={}",
                c,
                fast,
                exact
            );
        }
        assert_eq!(tonemap_to_srgb_u8([-1.0, f32::NAN, 0.0]), [1, 1, 1]);

        let mut reusable = Vec::new();
        render_volumetric_aurora_into(96, 48, 1.2, 0x1234_5678, 1.0, &mut reusable);
        let cap_after_first = reusable.capacity();
        render_volumetric_aurora_into(96, 48, 2.4, 0x1234_5678, 1.0, &mut reusable);
        assert_eq!(reusable.len(), 96 * 48 * 4);
        assert_eq!(reusable.capacity(), cap_after_first);
    }

    #[test]
    fn test_two_pass_glsl_shaders_and_sky_cache_key_deduplication() {
        assert!(!SKY_FRAG_BODY.trim().is_empty());
        assert!(!COMP_FRAG_BODY.trim().is_empty());

        // Pass 1 (SKY_FRAG_BODY): tiny FBO sky raymarcher with 28 steps & macro-band early-out
        for needle in [
            "uniform vec2 u_fbo_size_px;",
            "uniform float u_eff_aspect;",
            "uniform vec4 u_seed;",
            "uniform float u_time;",
            "uniform float u_intensity;",
            "const int STEPS = 28;",
            "if (macro < 0.015)",
            "continue;",
            "mapped_rgb",
        ] {
            assert!(
                SKY_FRAG_BODY.contains(needle),
                "SKY_FRAG_BODY missing required shader clause: {}",
                needle
            );
        }
        assert!(
            SKY_FRAG_BODY.find("aurora_macro_bands(") < SKY_FRAG_BODY.find("tri_noise_2d(sample_xz"),
            "Macro-band early-out must execute before tri_noise_2d"
        );
        assert!(
            !SKY_FRAG_BODY.contains("sd_rounded_box"),
            "SKY_FRAG_BODY must not perform full-res SDF/mountain compositing"
        );

        // Pass 2 (COMP_FRAG_BODY): crisp native composite sampling u_sky_tex with ZERO raymarch loop
        for needle in [
            "uniform sampler2D u_sky_tex;",
            "uniform vec4 u_rect_px;",
            "uniform vec4 u_radii_px;",
            "sd_rounded_box(",
            "far_ridge_v(",
            "near_ridge_v(",
            "procedural_stars(",
            "texture(u_sky_tex,",
            "tonemap_and_srgb(",
        ] {
            assert!(
                COMP_FRAG_BODY.contains(needle),
                "COMP_FRAG_BODY missing required composite clause: {}",
                needle
            );
        }
        assert!(
            !COMP_FRAG_BODY.contains("march_volumetric_aurora"),
            "COMP_FRAG_BODY must never raymarch (water reflection samples Pass 1 u_sky_tex)"
        );
        assert!(
            !COMP_FRAG_BODY.contains("tri_noise_2d"),
            "COMP_FRAG_BODY must not contain volumetric noise loops"
        );

        // Pass 1 FBO cache key deduplication within same 24 Hz time bucket & aspect bucket
        let seed = 0xA020_2A00_6606_0006;
        let aspect = eff_aspect_from_dims(1280.0, 720.0);
        let k1 = SkyPassCacheKey::from_params(1.005, seed, aspect, 0.92);
        let k2 = SkyPassCacheKey::from_params(1.035, seed, aspect + 0.005, 0.92);
        assert_eq!(k1, k2, "Same 24Hz time bucket & aspect bucket must deduplicate Pass 1");

        let k_next_frame = SkyPassCacheKey::from_params(1.06, seed, aspect, 0.92);
        assert_ne!(k1, k_next_frame, "Advancing across 24Hz boundary must invalidate Pass 1");
        assert_ne!(
            k1,
            SkyPassCacheKey::from_params(1.005, seed ^ 1, aspect, 0.92),
            "Seed change must invalidate Pass 1"
        );
        assert_ne!(
            k1,
            SkyPassCacheKey::from_params(1.005, seed, eff_aspect_from_dims(600.0, 500.0), 0.92),
            "Distinct aspect bucket must invalidate Pass 1"
        );
        assert_ne!(
            k1,
            SkyPassCacheKey::from_params(1.005, seed, aspect, 1.0),
            "Intensity change must invalidate Pass 1"
        );
    }

    #[test]
    fn test_release_cpu_aurora_scratch_frees_capacity_to_zero() {
        let mut bgra = vec![255u8; 64 * 48 * 4];
        composite_volumetric_aurora_into_bgra(&mut bgra, 64, 48, 1.5, 0x1234_5678, 1.0);
        let cap_before = AURORA_CPU_SCRATCH.with(|cell| {
            let s = cell.borrow();
            s.low_sky.capacity()
                + s.tmp.capacity()
                + s.far_col_v.capacity()
                + s.near_col_v.capacity()
                + s.rgba_scratch.capacity()
        });
        assert!(cap_before > 0, "Expected non-zero scratch capacity after CPU render");

        release_cpu_aurora_scratch();
        let cap_after = AURORA_CPU_SCRATCH.with(|cell| {
            let s = cell.borrow();
            (
                s.low_sky.capacity(),
                s.tmp.capacity(),
                s.far_col_v.capacity(),
                s.near_col_v.capacity(),
                s.rgba_scratch.capacity(),
            )
        });
        assert_eq!(cap_after, (0, 0, 0, 0, 0), "release_cpu_aurora_scratch must free all scratch buffers");
    }

    #[test]
    fn test_four_slot_sky_fbo_lru_pool_hits_across_three_distinct_surfaces() {
        let mut states: [(Option<SkyPassCacheKey>, u64); SKY_FBO_POOL_SLOTS] =
            [(None, 0); SKY_FBO_POOL_SLOTS];
        let mut seq = 0u64;
        let mut acquire = |key: SkyPassCacheKey| -> (usize, bool) {
            let (idx, hit) = pick_sky_lru_slot_idx(&states, key);
            seq = seq.wrapping_add(1);
            states[idx] = (Some(key), seq);
            (idx, hit)
        };

        let seed = 0xA020_2A00_6606_0006;
        let main_win = SkyPassCacheKey::from_params(2.01, seed, eff_aspect_from_dims(900.0, 620.0), 0.92);
        let hero_banner = SkyPassCacheKey::from_params(2.01, seed, eff_aspect_from_dims(680.0, 180.0), 1.0);
        let hud_card = SkyPassCacheKey::from_params(2.01, seed, eff_aspect_from_dims(420.0, 136.0), 0.92);

        // First frame warms 3 distinct FBO slots (3 misses)
        let (s0, h0) = acquire(main_win);
        let (s1, h1) = acquire(hero_banner);
        let (s2, h2) = acquire(hud_card);
        assert!(!h0 && !h1 && !h2);
        assert_ne!(s0, s1);
        assert_ne!(s1, s2);
        assert_ne!(s0, s2);

        // Subsequent frames within the same 24 Hz bucket hit 100% across all 3 surfaces (zero thrashing!)
        for _ in 0..8 {
            assert_eq!(acquire(main_win), (s0, true));
            assert_eq!(acquire(hero_banner), (s1, true));
            assert_eq!(acquire(hud_card), (s2, true));
        }

        // Adding a 4th and 5th surface evicts the least-recently-used slot cleanly
        let card4 = SkyPassCacheKey::from_params(2.01, seed ^ 1, eff_aspect_from_dims(300.0, 160.0), 1.0);
        let (s3, h3) = acquire(card4);
        assert!(!h3);
        assert_eq!(s3, 3);

        // Touch hero_banner, hud_card, card4 so main_win (s0) is LRU, then insert card5
        assert_eq!(acquire(hero_banner), (s1, true));
        assert_eq!(acquire(hud_card), (s2, true));
        assert_eq!(acquire(card4), (s3, true));
        let card5 = SkyPassCacheKey::from_params(2.01, seed ^ 2, eff_aspect_from_dims(260.0, 140.0), 1.0);
        assert_eq!(acquire(card5), (s0, false));
    }

    #[test]
    fn test_cpu_aurora_texture_cache_separates_surfaces_and_quantizes_24hz() {
        let ctx = egui::Context::default();
        let rect_main = Rect::from_min_size(Pos2::ZERO, egui::vec2(780.0, 580.0));
        let rect_hud = Rect::from_min_size(Pos2::new(20.0, 20.0), egui::vec2(420.0, 136.0));
        let seed = default_seed_for_theme(UiTheme::NordicAurora);

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect_main),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_volumetric_aurora_cpu_texture(
                    ctx,
                    &painter,
                    rect_main,
                    Rounding::same(8.0),
                    1.01,
                    seed,
                    0.92,
                    "builtin_aurora_window",
                );
                paint_volumetric_aurora_cpu_texture(
                    ctx,
                    &painter,
                    rect_hud,
                    Rounding::same(10.0),
                    1.02,
                    seed,
                    0.92,
                    "builtin_aurora_window",
                );
            },
        );

        let cache_id = egui::Id::new(AURORA_CPU_TEX_CACHE_ID);
        let (entry_count, tex_ids_distinct, buckets_equal) = ctx.data(|d| {
            let c = d.get_temp::<CpuAuroraTexCache>(cache_id).unwrap();
            let entries: Vec<&CpuAuroraTexEntry> = c.entries.values().collect();
            let distinct = entries.len() == 2 && entries[0].handle.id() != entries[1].handle.id();
            let same_bucket = entries.len() == 2 && entries[0].key.time_ms == entries[1].key.time_ms;
            (entries.len(), distinct, same_bucket)
        });
        assert_eq!(entry_count, 2, "Main window and HUD card must not share a CPU texture slot");
        assert!(tex_ids_distinct, "Distinct aspect surfaces must allocate distinct TextureIds");
        assert!(buckets_equal, "1.01s and 1.02s must quantize into the same 24 Hz bucket");

        // Overflow guard returns empty buffer safely instead of panicking
        assert!(render_volumetric_aurora_rgba(usize::MAX, 2, 1.0, seed, 1.0).is_empty());
        // Non-finite time_secs does not panic or poison key
        assert_eq!(
            SkyPassCacheKey::from_params(f32::NAN, seed, 1.5, f32::INFINITY),
            SkyPassCacheKey::from_params(0.0, seed, 1.5, 1.0)
        );
    }

    #[test]
    fn test_nordic_aurora_preserves_dark_starry_sky_around_volumetric_curtains() {
        let w = 192usize;
        let h = 108usize;
        let seed = default_seed_for_theme(UiTheme::NordicAurora);

        for &t in &[3.25_f64, 12.0_f64] {
            let rgba = render_volumetric_aurora_rgba(w, h, t, seed, 1.0);
            assert_eq!(rgba.len(), w * h * 4);

            let mut bright_curtain_px = 0usize;
            let mut upper_sky_total = 0usize;
            let mut upper_sky_dark = 0usize;
            let mut zenith_g_sum = 0u64;
            let mut zenith_count = 0u64;

            for y in 0..h {
                let v = 1.0 - (y as f32 + 0.5) / (h as f32);
                if v <= 0.32 {
                    continue;
                }
                for x in 0..w {
                    let idx = (y * w + x) * 4;
                    let r = rgba[idx];
                    let g = rgba[idx + 1];
                    let b = rgba[idx + 2];

                    upper_sky_total += 1;
                    if g < 48 {
                        upper_sky_dark += 1;
                    }
                    if (g >= 110 && g > r.saturating_add(16))
                        || (b >= 115 && (g >= 85 || r >= 80))
                    {
                        bright_curtain_px += 1;
                    }
                    if v > 0.88 {
                        zenith_g_sum += g as u64;
                        zenith_count += 1;
                    }
                }
            }

            assert!(
                bright_curtain_px > 120,
                "Expected luminous aurora curtains at t={:.2}s, found only {} bright pixels",
                t,
                bright_curtain_px
            );
            let dark_ratio = (upper_sky_dark as f32) / (upper_sky_total.max(1) as f32);
            assert!(
                dark_ratio >= 0.35,
                "Expected >=35% dark starry sky around aurora at t={:.2}s, got {:.1}%",
                t,
                dark_ratio * 100.0
            );
            let zenith_mean_g = (zenith_g_sum as f32) / (zenith_count.max(1) as f32);
            assert!(
                zenith_mean_g < 42.0,
                "Upper zenith band (v>0.88) should stay dark starry night at t={:.2}s, got mean green {:.1}",
                t,
                zenith_mean_g
            );
        }
    }
}
