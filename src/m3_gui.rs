//! Pure-Rust Material 3 Expressive UI renderer & spring-physics state machine.
//! - Embedded 4x-supersampled Google Nunito (SIL OFL 1.1) ASCII + Cyrillic alpha atlas (`NUN2`).
//! - Underdamped spring physics for expressive bounce, hover expand, press squish, and shape morphing
//!   (pill <-> rounded square) + SDF-clipped tactile ink ripples.
//! - Zero external crates — identical rendering on Windows and Linux/AppImage.

#![allow(dead_code)]

use std::collections::HashMap;

pub const WIN_W: usize = 900;
pub const WIN_H: usize = 640;

const NUNITO_DATA: &[u8] = include_bytes!("nunito_font.bin");

#[derive(Clone, Copy)]
struct GlyphMeta {
    code: u32,
    w: u16,
    h: u16,
    off_x: i16,
    off_y: i16,
    adv_x: u16,
    data_off: u32,
}

struct FontTier {
    px: u16,
    ascent: u16,
    _line_h: u16,
    glyphs: Vec<GlyphMeta>,
    map: HashMap<u32, usize>,
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn read_i16(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([b[off], b[off + 1]])
}
fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

struct NunitoAtlas {
    tiers: Vec<FontTier>,
    atlas: &'static [u8],
}

impl NunitoAtlas {
    fn parse() -> Self {
        let magic = read_u32(NUNITO_DATA, 0);
        debug_assert_eq!(magic, 0x4E55_4E32);
        let num_tiers = read_u32(NUNITO_DATA, 4) as usize;
        let mut off = 8usize;
        let mut tiers = Vec::with_capacity(num_tiers);
        for _ in 0..num_tiers {
            let px = read_u16(NUNITO_DATA, off);
            let ascent = read_u16(NUNITO_DATA, off + 2);
            let line_h = read_u16(NUNITO_DATA, off + 4);
            let gcount = read_u16(NUNITO_DATA, off + 6) as usize;
            off += 8;
            let mut glyphs = Vec::with_capacity(gcount);
            let mut map = HashMap::with_capacity(gcount);
            for i in 0..gcount {
                let code = read_u32(NUNITO_DATA, off);
                let w = read_u16(NUNITO_DATA, off + 4);
                let h = read_u16(NUNITO_DATA, off + 6);
                let off_x = read_i16(NUNITO_DATA, off + 8);
                let off_y = read_i16(NUNITO_DATA, off + 10);
                let adv_x = read_u16(NUNITO_DATA, off + 12);
                let data_off = read_u32(NUNITO_DATA, off + 14);
                map.insert(code, i);
                glyphs.push(GlyphMeta {
                    code,
                    w,
                    h,
                    off_x,
                    off_y,
                    adv_x,
                    data_off,
                });
                off += 18;
            }
            tiers.push(FontTier {
                px,
                ascent,
                _line_h: line_h,
                glyphs,
                map,
            });
        }
        let atlas_len = read_u32(NUNITO_DATA, off) as usize;
        off += 4;
        let atlas = &NUNITO_DATA[off..off + atlas_len];
        Self { tiers, atlas }
    }

    fn glyph(&self, tier: usize, ch: char) -> GlyphMeta {
        let t = &self.tiers[tier.min(self.tiers.len() - 1)];
        let c = ch as u32;
        if let Some(&idx) = t.map.get(&c) {
            t.glyphs[idx]
        } else if let Some(&idx) = t.map.get(&(b'?' as u32)) {
            t.glyphs[idx]
        } else {
            GlyphMeta {
                code: 32,
                w: 0,
                h: 0,
                off_x: 0,
                off_y: 0,
                adv_x: 6,
                data_off: 0,
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub surface_low: u32,
    pub surface: u32,
    pub surface_high: u32,
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub outline: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub error_container: u32,
    pub on_error_container: u32,
    pub success_container: u32,
    pub on_success_container: u32,
    pub log_bg: u32,
    pub log_fg: u32,
}

pub const LIGHT: Palette = Palette {
    bg: 0x00FEF7FF,
    surface_low: 0x00F7F2FA,
    surface: 0x00F3EDF7,
    surface_high: 0x00ECE6F0,
    primary: 0x006750A4,
    on_primary: 0x00FFFFFF,
    primary_container: 0x00EADDFF,
    on_primary_container: 0x0021005D,
    secondary_container: 0x00E8DEF8,
    on_secondary_container: 0x001D192B,
    tertiary_container: 0x00FFD8E4,
    on_tertiary_container: 0x0031111D,
    outline: 0x00CAC4D0,
    on_surface: 0x001D1B20,
    on_surface_variant: 0x0049454F,
    error_container: 0x00F9DEDC,
    on_error_container: 0x00410E0B,
    success_container: 0x00C4EED0,
    on_success_container: 0x00072711,
    log_bg: 0x001D1B20,
    log_fg: 0x00E6E0E9,
};

pub const DARK: Palette = Palette {
    bg: 0x00141218,
    surface_low: 0x001D1B20,
    surface: 0x00211F26,
    surface_high: 0x002B2930,
    primary: 0x00D0BCFF,
    on_primary: 0x00381E72,
    primary_container: 0x004F378B,
    on_primary_container: 0x00EADDFF,
    secondary_container: 0x004A4458,
    on_secondary_container: 0x00E8DEF8,
    tertiary_container: 0x00633B48,
    on_tertiary_container: 0x00FFD8E4,
    outline: 0x0049454F,
    on_surface: 0x00E6E0E9,
    on_surface_variant: 0x00CAC4D0,
    error_container: 0x008C1D18,
    on_error_container: 0x00F9DEDC,
    success_container: 0x000F5223,
    on_success_container: 0x00C4EED0,
    log_bg: 0x000E0D12,
    log_fg: 0x00E6E0E9,
};

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// Damped spring for Material 3 Expressive motion (playful overshoot & smooth settle).
#[derive(Clone, Copy)]
struct Spring {
    val: f32,
    vel: f32,
}

impl Spring {
    fn new(v: f32) -> Self {
        Self { val: v, vel: 0.0 }
    }
    /// Advances spring toward `target`. Returns true if still moving.
    fn step(&mut self, target: f32, dt: f32, stiffness: f32, damping: f32) -> bool {
        let force = (target - self.val) * stiffness - self.vel * damping;
        self.vel += force * dt;
        self.val += self.vel * dt;
        if (target - self.val).abs() < 0.01 && self.vel.abs() < 0.02 {
            self.val = target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }
}

#[derive(Clone, Copy)]
struct AnimState {
    hover: Spring,  // 0..1
    press: Spring,  // 0..1 (underdamped bounce!)
    radius: Spring, // corner radius in px (morphs pill <-> squircle!)
    sel: Spring,    // 0..1 selection state for chips / switch
}

impl AnimState {
    fn new(init_radius: f32, init_sel: f32) -> Self {
        Self {
            hover: Spring::new(0.0),
            press: Spring::new(0.0),
            radius: Spring::new(init_radius),
            sel: Spring::new(init_sel),
        }
    }
}

#[derive(Clone)]
struct Ripple {
    id: String,
    cx: f32,
    cy: f32,
    t: f32, // 0..1
    color: u32,
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub buf: Vec<u32>,
    font: NunitoAtlas,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            buf: vec![0; w * h],
            font: NunitoAtlas::parse(),
        }
    }

    pub fn clear(&mut self, color: u32) {
        self.buf.fill(color);
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, color: u32, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.004 {
            return;
        }
        let idx = (y as usize) * self.w + (x as usize);
        if a >= 0.996 {
            self.buf[idx] = color;
            return;
        }
        let dst = self.buf[idx];
        let sr = ((color >> 16) & 0xFF) as f32;
        let sg = ((color >> 8) & 0xFF) as f32;
        let sb = (color & 0xFF) as f32;
        let dr = ((dst >> 16) & 0xFF) as f32;
        let dg = ((dst >> 8) & 0xFF) as f32;
        let db = (dst & 0xFF) as f32;
        let inv = 1.0 - a;
        let rr = (sr * a + dr * inv) as u32;
        let rg = (sg * a + dg * inv) as u32;
        let rb = (sb * a + db * inv) as u32;
        self.buf[idx] = (rr << 16) | (rg << 8) | rb;
    }

    #[inline]
    fn sdf_round_rect(px: f32, py: f32, r: Rect, rad: f32) -> f32 {
        let cx = (r.x as f32) + (r.w as f32) * 0.5;
        let cy = (r.y as f32) + (r.h as f32) * 0.5;
        let hw = (r.w as f32) * 0.5 - rad;
        let hh = (r.h as f32) * 0.5 - rad;
        let dx = (px - cx).abs() - hw;
        let dy = (py - cy).abs() - hh;
        let qx = dx.max(0.0);
        let qy = dy.max(0.0);
        (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - rad
    }

    /// Anti-aliased SDF rounded rectangle.
    pub fn fill_round_rect(&mut self, r: Rect, radius: f32, color: u32) {
        let rad = radius.clamp(0.0, ((r.w.min(r.h)) as f32) * 0.5);
        let x0 = (r.x - 1).max(0);
        let y0 = (r.y - 1).max(0);
        let x1 = (r.x + r.w + 1).min(self.w as i32);
        let y1 = (r.y + r.h + 1).min(self.h as i32);

        for y in y0..y1 {
            let py = (y as f32) + 0.5;
            for x in x0..x1 {
                let dist = Self::sdf_round_rect((x as f32) + 0.5, py, r, rad);
                if dist < 0.75 {
                    self.blend_px(x, y, color, (0.5 - dist).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Tactile ripple circle clipped inside a morphing rounded rectangle.
    fn draw_ripple_clipped(&mut self, r: Rect, radius: f32, rip: &Ripple) {
        let rad = radius.clamp(0.0, ((r.w.min(r.h)) as f32) * 0.5);
        let max_d = ((r.w * r.w + r.h * r.h) as f32).sqrt() * 0.92;
        let cur_r = max_d * (1.0 - (1.0 - rip.t).powi(3));
        let alpha = (1.0 - rip.t).powf(1.4) * 0.28;
        if alpha <= 0.005 {
            return;
        }
        let x0 = (r.x - 1).max(0);
        let y0 = (r.y - 1).max(0);
        let x1 = (r.x + r.w + 1).min(self.w as i32);
        let y1 = (r.y + r.h + 1).min(self.h as i32);

        for y in y0..y1 {
            let py = (y as f32) + 0.5;
            for x in x0..x1 {
                let px = (x as f32) + 0.5;
                let d_rect = Self::sdf_round_rect(px, py, r, rad);
                if d_rect >= 0.75 {
                    continue;
                }
                let d_circ = ((px - rip.cx).powi(2) + (py - rip.cy).powi(2)).sqrt() - cur_r;
                if d_circ < 0.75 {
                    let mask = (0.5 - d_rect).clamp(0.0, 1.0) * (0.5 - d_circ).clamp(0.0, 1.0);
                    self.blend_px(x, y, rip.color, alpha * mask);
                }
            }
        }
    }

    pub fn stroke_round_rect(&mut self, r: Rect, radius: f32, thickness: f32, color: u32) {
        let rad = radius.clamp(0.0, ((r.w.min(r.h)) as f32) * 0.5);
        let half_t = thickness * 0.5;
        let x0 = (r.x - 2).max(0);
        let y0 = (r.y - 2).max(0);
        let x1 = (r.x + r.w + 2).min(self.w as i32);
        let y1 = (r.y + r.h + 2).min(self.h as i32);

        for y in y0..y1 {
            let py = (y as f32) + 0.5;
            for x in x0..x1 {
                let dist = Self::sdf_round_rect((x as f32) + 0.5, py, r, rad);
                let ad = dist.abs() - half_t;
                if ad < 0.75 {
                    self.blend_px(x, y, color, (0.5 - ad).clamp(0.0, 1.0));
                }
            }
        }
    }

    pub fn text_width(&self, s: &str, tier: usize) -> i32 {
        let mut w = 0i32;
        for ch in s.chars() {
            if ch != '\n' {
                w += self.font.glyph(tier, ch).adv_x as i32;
            }
        }
        w
    }

    pub fn draw_text_baseline(&mut self, mut pen_x: i32, baseline_y: i32, s: &str, tier: usize, color: u32) {
        let t_idx = tier.min(self.font.tiers.len() - 1);
        for ch in s.chars() {
            if ch == '\n' {
                continue;
            }
            let g = self.font.glyph(t_idx, ch);
            if g.w > 0 && g.h > 0 {
                let gx = pen_x + g.off_x as i32;
                let gy = baseline_y + g.off_y as i32;
                let base = g.data_off as usize;
                for row in 0..(g.h as usize) {
                    let row_off = base + row * (g.w as usize);
                    for col in 0..(g.w as usize) {
                        let a = self.font.atlas[row_off + col];
                        if a > 2 {
                            self.blend_px(gx + col as i32, gy + row as i32, color, (a as f32) / 255.0);
                        }
                    }
                }
            }
            pen_x += g.adv_x as i32;
        }
    }

    pub fn draw_text(&mut self, x: i32, y: i32, s: &str, tier: usize, color: u32) {
        let asc = self.font.tiers[tier.min(self.font.tiers.len() - 1)].ascent as i32;
        self.draw_text_baseline(x, y + asc, s, tier, color);
    }

    pub fn draw_text_centered(&mut self, r: Rect, s: &str, tier: usize, color: u32) {
        let tw = self.text_width(s, tier);
        let px = self.font.tiers[tier.min(self.font.tiers.len() - 1)].px as i32;
        let tx = r.x + (r.w - tw) / 2;
        let cap_h = (px * 70) / 100;
        let baseline_y = r.y + (r.h + cap_h) / 2;
        self.draw_text_baseline(tx, baseline_y, s, tier, color);
    }

    pub fn draw_text_clipped(&mut self, x: i32, y: i32, max_w: i32, s: &str, tier: usize, color: u32) {
        if self.text_width(s, tier) <= max_w {
            self.draw_text(x, y, s, tier, color);
            return;
        }
        let chars: Vec<char> = s.chars().collect();
        let mut keep = chars.len();
        while keep > 0 {
            let tail: String = chars[chars.len() - keep..].iter().collect();
            let cand = format!("…{}", tail);
            if self.text_width(&cand, tier) <= max_w {
                self.draw_text(x, y, &cand, tier, color);
                return;
            }
            keep -= 1;
        }
        self.draw_text(x, y, "…", tier, color);
    }
}

fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |ca: u32, cb: u32| -> u32 {
        ((ca as f32) * (1.0 - t) + (cb as f32) * t).clamp(0.0, 255.0) as u32
    };
    let r = mix((a >> 16) & 0xFF, (b >> 16) & 0xFF);
    let g = mix((a >> 8) & 0xFF, (b >> 8) & 0xFF);
    let bl = mix(a & 0xFF, b & 0xFF);
    (r << 16) | (g << 8) | bl
}

fn brighten(c: u32, amt: i32) -> u32 {
    let r = (((c >> 16) & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    let g = (((c >> 8) & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    let b = ((c & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    (r << 16) | (g << 8) | b
}

#[derive(Clone)]
pub struct TargetChip {
    pub id: String,
    pub label: String,
    pub group: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BuildStatus {
    Ready,
    Ok,
    Err,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FocusField {
    None,
    Input,
    Output,
}

pub struct GuiApp {
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub dark: bool,
    pub input_path: String,
    pub output_path: String,
    pub targets: Vec<TargetChip>,
    pub selected_target: usize,
    pub opt_label: Option<String>,
    pub opt_enabled: bool,
    pub can_run: bool,
    pub status: BuildStatus,
    pub status_text: String,
    pub logs: Vec<String>,
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub pressed_id: Option<String>,
    pub focus: FocusField,
    pub hitboxes: Vec<(Rect, String)>,
    anims: HashMap<String, AnimState>,
    ripples: Vec<Ripple>,
    pub needs_anim: bool,
}

impl GuiApp {
    pub fn new(
        title: &str,
        subtitle: &str,
        badge: &str,
        targets: Vec<TargetChip>,
        default_target: usize,
        default_input: &str,
        default_output: &str,
        opt_label: Option<&str>,
        can_run: bool,
    ) -> Self {
        Self {
            title: title.to_string(),
            subtitle: subtitle.to_string(),
            badge: badge.to_string(),
            dark: true,
            input_path: default_input.to_string(),
            output_path: default_output.to_string(),
            targets,
            selected_target: default_target,
            opt_label: opt_label.map(|s| s.to_string()),
            opt_enabled: false,
            can_run,
            status: BuildStatus::Ready,
            status_text: "Ready".to_string(),
            logs: vec![
                format!("{} initialized (Material 3 Expressive • Google Nunito).", title),
                "Перетащи .manda файл, нажми Browse или впиши путь и жми Build.".to_string(),
            ],
            mouse_x: -1,
            mouse_y: -1,
            pressed_id: None,
            focus: FocusField::None,
            hitboxes: Vec::new(),
            anims: HashMap::new(),
            ripples: Vec::new(),
            needs_anim: false,
        }
    }

    pub fn log_result(&mut self, ok: bool, summary: &str, lines: Vec<String>) {
        self.status = if ok {
            BuildStatus::Ok
        } else {
            BuildStatus::Err
        };
        self.status_text = summary.to_string();
        self.logs = lines;
    }

    pub fn current_target_id(&self) -> &str {
        &self.targets[self.selected_target].id
    }

    fn anim_target(&mut self, id: &str, base_r: Rect, rest_rad: f32, press_rad: f32, selected: bool, dt: f32) -> (Rect, f32, f32, f32) {
        let hovered = base_r.contains(self.mouse_x, self.mouse_y);
        let pressed = self.pressed_id.as_deref() == Some(id);
        let init_r = if selected { press_rad } else { rest_rad };
        let st = self
            .anims
            .entry(id.to_string())
            .or_insert_with(|| AnimState::new(init_r, if selected { 1.0 } else { 0.0 }));

        let target_hover = if hovered { 1.0 } else { 0.0 };
        let target_press = if pressed { 1.0 } else { 0.0 };
        let target_sel = if selected { 1.0 } else { 0.0 };
        // M3 Expressive shape morph:
        // rest = full pill -> selected = rounded square -> pressed = tight squircle!
        let target_rad = if pressed {
            press_rad
        } else if selected {
            (rest_rad * 0.56).max(press_rad + 1.0)
        } else {
            rest_rad
        };

        // Underdamped spring constants for playful Expressive overshoot bounce!
        let mut active = false;
        active |= st.hover.step(target_hover, dt, 460.0, 26.0);
        active |= st.press.step(target_press, dt, 580.0, 19.0);
        active |= st.radius.step(target_rad, dt, 520.0, 22.0);
        active |= st.sel.step(target_sel, dt, 420.0, 24.0);
        if active {
            self.needs_anim = true;
        }

        // Expressive bounce geometry:
        // hover slightly expands button (+4w, +2h); press squishes (-4w, -3h) & jumps/dips (+2y);
        // on release, underdamped spring overshoots briefly -> juicy "jump" feel!
        let dw = (st.hover.val * 5.0 - st.press.val * 6.0).round() as i32;
        let dh = (st.hover.val * 2.0 - st.press.val * 4.0).round() as i32;
        let dy = (st.press.val * 2.5 - st.hover.val * 1.2).round() as i32;
        let mr = Rect::new(
            base_r.x - dw / 2,
            base_r.y - dh / 2 + dy,
            (base_r.w + dw).max(16),
            (base_r.h + dh).max(16),
        );
        let max_rad = (mr.w.min(mr.h) as f32) * 0.5;
        (mr, st.radius.val.clamp(4.0, max_rad), st.hover.val, st.sel.val)
    }

    pub fn tick(&mut self, dt: f32) {
        let dt = dt.clamp(0.001, 0.05);
        self.needs_anim = false;
        for rip in &mut self.ripples {
            rip.t += dt * 2.4;
        }
        self.ripples.retain(|r| r.t < 1.0);
        if !self.ripples.is_empty() {
            self.needs_anim = true;
        }
    }

    fn draw_expressive_btn(
        &mut self,
        c: &mut Canvas,
        id: &str,
        base_r: Rect,
        label: &str,
        bg: u32,
        fg: u32,
        border: Option<u32>,
        rest_rad: f32,
        press_rad: f32,
        tier: usize,
        selected: bool,
        dt: f32,
    ) {
        let (mr, rad, hov, _) = self.anim_target(id, base_r, rest_rad, press_rad, selected, dt);
        let fill = brighten(bg, (hov * 18.0) as i32);
        c.fill_round_rect(mr, rad, fill);
        for rip in &self.ripples {
            if rip.id == id {
                c.draw_ripple_clipped(mr, rad, rip);
            }
        }
        if let Some(bc) = border {
            c.stroke_round_rect(mr, rad, 1.5, bc);
        }
        c.draw_text_centered(mr, label, tier, fg);
        self.hitboxes.push((base_r, id.to_string()));
    }

    pub fn render(&mut self, c: &mut Canvas) {
        self.tick(1.0 / 60.0);
        let dt = 1.0 / 60.0;
        let p = if self.dark { DARK } else { LIGHT };
        c.clear(p.bg);
        self.hitboxes.clear();

        // ---- Top App Bar ----
        let top_r = Rect::new(20, 16, WIN_W as i32 - 40, 72);
        c.fill_round_rect(top_r, 24.0, p.surface);

        let emblem = Rect::new(36, 30, 44, 44);
        c.fill_round_rect(emblem, 15.0, p.primary);
        c.draw_text_centered(emblem, "G", 3, p.on_primary);

        c.draw_text_baseline(92, 49, &self.title, 3, p.on_surface);
        c.draw_text_baseline(92, 71, &self.subtitle, 0, p.on_surface_variant);

        let bw = c.text_width(&self.badge, 1) + 28;
        let badge_r = Rect::new(WIN_W as i32 - 148 - bw, 36, bw, 32);
        c.fill_round_rect(badge_r, 16.0, p.secondary_container);
        c.draw_text_centered(badge_r, &self.badge, 1, p.on_secondary_container);

        let theme_r = Rect::new(WIN_W as i32 - 134, 34, 96, 36);
        let theme_lbl = if self.dark { "Light" } else { "Dark" };
        self.draw_expressive_btn(
            c, "theme", theme_r, theme_lbl,
            p.surface_high, p.on_surface, Some(p.outline),
            18.0, 9.0, 1, false, dt,
        );

        // ---- Source & Output Card ----
        let io_card = Rect::new(20, 102, WIN_W as i32 - 40, 134);
        c.fill_round_rect(io_card, 24.0, p.surface_low);

        c.draw_text_baseline(42, 126, "SOURCE (.manda)", 0, p.primary);
        let in_box = Rect::new(40, 132, WIN_W as i32 - 202, 34);
        c.fill_round_rect(in_box, 12.0, p.surface_high);
        if self.focus == FocusField::Input {
            c.stroke_round_rect(in_box, 12.0, 2.0, p.primary);
        } else {
            c.stroke_round_rect(in_box, 12.0, 1.0, p.outline);
        }
        c.draw_text_clipped(54, in_box.y + 9, in_box.w - 28, &self.input_path, 1, p.on_surface);
        self.hitboxes.push((in_box, "focus_in".to_string()));

        let browse_r = Rect::new(WIN_W as i32 - 150, 132, 110, 34);
        self.draw_expressive_btn(
            c, "browse", browse_r, "Browse",
            p.primary_container, p.on_primary_container, None,
            17.0, 9.0, 1, false, dt,
        );

        c.draw_text_baseline(42, 184, "OUTPUT PATH", 0, p.primary);
        let out_box = Rect::new(40, 190, WIN_W as i32 - 202, 34);
        c.fill_round_rect(out_box, 12.0, p.surface_high);
        if self.focus == FocusField::Output {
            c.stroke_round_rect(out_box, 12.0, 2.0, p.primary);
        } else {
            c.stroke_round_rect(out_box, 12.0, 1.0, p.outline);
        }
        c.draw_text_clipped(54, out_box.y + 9, out_box.w - 28, &self.output_path, 1, p.on_surface);
        self.hitboxes.push((out_box, "focus_out".to_string()));

        if let Some(ref olbl) = self.opt_label.clone() {
            let opt_r = Rect::new(WIN_W as i32 - 150, 190, 110, 34);
            let (mr, rad, hov, sel) = self.anim_target("opt", opt_r, 17.0, 10.0, self.opt_enabled, dt);
            let bg = lerp_color(p.surface_high, p.tertiary_container, sel);
            let fg = lerp_color(p.on_surface_variant, p.on_tertiary_container, sel);
            c.fill_round_rect(mr, rad, brighten(bg, (hov * 16.0) as i32));
            for rip in &self.ripples {
                if rip.id == "opt" {
                    c.draw_ripple_clipped(mr, rad, rip);
                }
            }
            c.stroke_round_rect(mr, rad, 1.5, lerp_color(p.outline, p.primary, sel));
            // Expressive sliding switch dot inside pill
            let dot_size = (10.0 + sel * 4.0).round() as i32;
            let dot_r = Rect::new(mr.x + 12, mr.y + (mr.h - dot_size) / 2, dot_size, dot_size);
            c.fill_round_rect(dot_r, dot_size as f32 * 0.5, lerp_color(p.outline, p.primary, sel));
            let text_r = Rect::new(mr.x + 26, mr.y, mr.w - 34, mr.h);
            c.draw_text_centered(text_r, olbl, 1, fg);
            self.hitboxes.push((opt_r, "opt".to_string()));
        }

        // ---- Targets Card ----
        let tgt_h = if self.targets.len() > 6 { 138 } else { 90 };
        let tgt_card = Rect::new(20, 250, WIN_W as i32 - 40, tgt_h);
        c.fill_round_rect(tgt_card, 24.0, p.surface_low);
        c.draw_text_baseline(42, 274, "TARGET ARCHITECTURE", 0, p.primary);

        let cols = if self.targets.len() > 7 {
            7
        } else {
            self.targets.len().max(1)
        };
        let gap = 8;
        let inner_w = (WIN_W as i32 - 80) - gap * (cols as i32 - 1);
        let chip_w = (inner_w / (cols as i32)).min(240);
        let chip_h = 36;

        let targets = self.targets.clone();
        for (i, t) in targets.iter().enumerate() {
            let row = (i / cols) as i32;
            let col = (i % cols) as i32;
            let r = Rect::new(40 + col * (chip_w + gap), 286 + row * (chip_h + 10), chip_w, chip_h);
            let selected = i == self.selected_target;
            let (bg, fg, border) = if selected {
                (p.primary, p.on_primary, None)
            } else if t.group == "alt" {
                (p.tertiary_container, p.on_tertiary_container, Some(p.outline))
            } else {
                (p.surface_high, p.on_surface, Some(p.outline))
            };
            let tid = format!("target:{}", i);
            self.draw_expressive_btn(
                c, &tid, r, &t.label,
                bg, fg, border,
                18.0, 8.0, 1, selected, dt,
            );
        }

        // ---- Primary Expressive Actions Row (pill -> squircle morph + overshoot bounce!) ----
        let act_y = 250 + tgt_h + 16;
        let build_r = Rect::new(20, act_y, 220, 52);
        self.draw_expressive_btn(
            c, "build", build_r, "Build",
            p.primary, p.on_primary, None,
            26.0, 12.0, 2, false, dt,
        );

        let check_r = Rect::new(256, act_y, 150, 52);
        self.draw_expressive_btn(
            c, "check", check_r, "Check",
            p.secondary_container, p.on_secondary_container, None,
            26.0, 12.0, 2, false, dt,
        );

        if self.can_run {
            let run_r = Rect::new(422, act_y, 150, 52);
            self.draw_expressive_btn(
                c, "run", run_r, "Run",
                p.surface_high, p.on_surface, Some(p.primary),
                26.0, 12.0, 2, false, dt,
            );
        }

        let (sbg, sfg) = match self.status {
            BuildStatus::Ready => (p.surface_high, p.on_surface_variant),
            BuildStatus::Ok => (p.success_container, p.on_success_container),
            BuildStatus::Err => (p.error_container, p.on_error_container),
        };
        let status_r = Rect::new(WIN_W as i32 - 280, act_y + 8, 260, 36);
        c.fill_round_rect(status_r, 18.0, sbg);
        c.draw_text_centered(status_r, &self.status_text, 1, sfg);

        // ---- Output / Log Console Card ----
        let log_y = act_y + 68;
        let log_h = (WIN_H as i32) - log_y - 20;
        let log_r = Rect::new(20, log_y, WIN_W as i32 - 40, log_h);
        c.fill_round_rect(log_r, 24.0, p.log_bg);
        c.stroke_round_rect(log_r, 24.0, 1.0, p.outline);

        c.draw_text_baseline(42, log_y + 28, "COMPILER OUTPUT", 0, p.primary);
        let mut ly = log_y + 38;
        let max_lines = ((log_h - 48) / 18).max(1) as usize;
        for line in self.logs.iter().take(max_lines) {
            c.draw_text_clipped(42, ly, WIN_W as i32 - 84, line, 0, p.log_fg);
            ly += 18;
        }
    }

    pub fn handle_mouse_down(&mut self, x: i32, y: i32) {
        self.mouse_x = x;
        self.mouse_y = y;
        self.pressed_id = None;
        for (r, id) in self.hitboxes.iter().rev() {
            if r.contains(x, y) {
                self.pressed_id = Some(id.clone());
                self.ripples.push(Ripple {
                    id: id.clone(),
                    cx: x as f32,
                    cy: y as f32,
                    t: 0.0,
                    color: 0x00FFFFFF,
                });
                self.needs_anim = true;
                break;
            }
        }
    }

    pub fn handle_mouse_up(&mut self, x: i32, y: i32) -> Option<String> {
        self.mouse_x = x;
        self.mouse_y = y;
        let pressed = self.pressed_id.take()?;
        self.needs_anim = true;
        // Fire action only if released inside the same control
        let still_inside = self
            .hitboxes
            .iter()
            .any(|(r, id)| id == &pressed && r.contains(x, y));
        if !still_inside {
            return None;
        }
        self.focus = FocusField::None;
        match pressed.as_str() {
            "theme" => {
                self.dark = !self.dark;
                None
            }
            "opt" => {
                self.opt_enabled = !self.opt_enabled;
                Some("opt_changed".to_string())
            }
            "focus_in" => {
                self.focus = FocusField::Input;
                None
            }
            "focus_out" => {
                self.focus = FocusField::Output;
                None
            }
            s if s.starts_with("target:") => {
                if let Ok(idx) = s[7..].parse::<usize>() {
                    if idx < self.targets.len() {
                        self.selected_target = idx;
                        return Some(format!("target_changed:{}", idx));
                    }
                }
                None
            }
            other => Some(other.to_string()),
        }
    }

    pub fn handle_char(&mut self, ch: char) {
        let target = match self.focus {
            FocusField::Input => &mut self.input_path,
            FocusField::Output => &mut self.output_path,
            FocusField::None => return,
        };
        if ch == '\x08' || ch == '\x7f' {
            target.pop();
        } else if !ch.is_control() {
            target.push(ch);
        }
    }
}
