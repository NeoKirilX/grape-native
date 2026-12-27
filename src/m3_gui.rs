//! Pure-Rust Material 3 / Material 3 Expressive software UI renderer & state machine.
//! Zero external crates. Renders crisp SDF rounded shapes, tonal elevation layers,
//! expressive pill chips, FAB buttons, switches, and proportional bitmap text into a
//! 32-bit BGRA framebuffer displayed by Win32 (Windows) or raw X11 Unix socket (Linux).

#![allow(dead_code)]

pub const WIN_W: usize = 900;
pub const WIN_H: usize = 640;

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
    pub error: u32,
    pub error_container: u32,
    pub on_error_container: u32,
    pub success: u32,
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
    error: 0x00B3261E,
    error_container: 0x00F9DEDC,
    on_error_container: 0x00410E0B,
    success: 0x00146C2E,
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
    error: 0x00F2B8B5,
    error_container: 0x008C1D18,
    on_error_container: 0x00F9DEDC,
    success: 0x006DD58C,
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

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub buf: Vec<u32>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            buf: vec![0; w * h],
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

    /// Anti-aliased SDF rounded rectangle.
    pub fn fill_round_rect(&mut self, r: Rect, radius: f32, color: u32) {
        let rad = radius.min((r.w as f32) * 0.5).min((r.h as f32) * 0.5);
        let cx = (r.x as f32) + (r.w as f32) * 0.5;
        let cy = (r.y as f32) + (r.h as f32) * 0.5;
        let hw = (r.w as f32) * 0.5 - rad;
        let hh = (r.h as f32) * 0.5 - rad;

        let x0 = (r.x - 1).max(0);
        let y0 = (r.y - 1).max(0);
        let x1 = (r.x + r.w + 1).min(self.w as i32);
        let y1 = (r.y + r.h + 1).min(self.h as i32);

        for y in y0..y1 {
            let dy = ((y as f32) + 0.5 - cy).abs() - hh;
            let qy = dy.max(0.0);
            for x in x0..x1 {
                let dx = ((x as f32) + 0.5 - cx).abs() - hw;
                let qx = dx.max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - rad;
                if dist < 0.75 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    /// Anti-aliased rounded rectangle outline.
    pub fn stroke_round_rect(&mut self, r: Rect, radius: f32, thickness: f32, color: u32) {
        let rad = radius.min((r.w as f32) * 0.5).min((r.h as f32) * 0.5);
        let cx = (r.x as f32) + (r.w as f32) * 0.5;
        let cy = (r.y as f32) + (r.h as f32) * 0.5;
        let hw = (r.w as f32) * 0.5 - rad;
        let hh = (r.h as f32) * 0.5 - rad;
        let half_t = thickness * 0.5;

        let x0 = (r.x - 2).max(0);
        let y0 = (r.y - 2).max(0);
        let x1 = (r.x + r.w + 2).min(self.w as i32);
        let y1 = (r.y + r.h + 2).min(self.h as i32);

        for y in y0..y1 {
            let dy = ((y as f32) + 0.5 - cy).abs() - hh;
            let qy = dy.max(0.0);
            for x in x0..x1 {
                let dx = ((x as f32) + 0.5 - cx).abs() - hw;
                let qx = dx.max(0.0);
                let dist = (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - rad;
                let ad = dist.abs() - half_t;
                if ad < 0.75 {
                    let cov = (0.5 - ad).clamp(0.0, 1.0);
                    self.blend_px(x, y, color, cov);
                }
            }
        }
    }

    pub fn text_width(&self, s: &str, scale: i32) -> i32 {
        (s.chars().count() as i32) * 6 * scale - scale
    }

    pub fn draw_text(&mut self, mut x: i32, y: i32, s: &str, scale: i32, color: u32) {
        let sc = scale.max(1);
        for ch in s.chars() {
            if ch == '\n' {
                continue;
            }
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits & (1 << (4 - col))) != 0 {
                        for sy in 0..sc {
                            for sx in 0..sc {
                                self.blend_px(
                                    x + (col as i32) * sc + sx,
                                    y + (row as i32) * sc + sy,
                                    color,
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
            x += 6 * sc;
        }
    }

    pub fn draw_text_centered(&mut self, r: Rect, s: &str, scale: i32, color: u32) {
        let tw = self.text_width(s, scale);
        let th = 7 * scale;
        let tx = r.x + (r.w - tw) / 2;
        let ty = r.y + (r.h - th) / 2;
        self.draw_text(tx, ty, s, scale, color);
    }

    pub fn draw_text_clipped(&mut self, x: i32, y: i32, max_w: i32, s: &str, scale: i32, color: u32) {
        let char_w = 6 * scale;
        let max_chars = ((max_w / char_w).max(1)) as usize;
        let chars: Vec<char> = s.chars().collect();
        if chars.len() <= max_chars {
            self.draw_text(x, y, s, scale, color);
        } else {
            let mut clipped: String = "...".to_string();
            let keep = max_chars.saturating_sub(3);
            let tail: String = chars[chars.len() - keep..].iter().collect();
            clipped.push_str(&tail);
            self.draw_text(x, y, &clipped, scale, color);
        }
    }

    pub fn draw_button(
        &mut self,
        r: Rect,
        label: &str,
        bg: u32,
        fg: u32,
        border: Option<u32>,
        radius: f32,
        scale: i32,
        hovered: bool,
    ) {
        let fill = if hovered { brighten(bg, 14) } else { bg };
        self.fill_round_rect(r, radius, fill);
        if let Some(bc) = border {
            self.stroke_round_rect(r, radius, 1.5, bc);
        }
        self.draw_text_centered(r, label, scale, fg);
    }
}

fn brighten(c: u32, amt: i32) -> u32 {
    let r = (((c >> 16) & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    let g = (((c >> 8) & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    let b = ((c & 0xFF) as i32 + amt).clamp(0, 255) as u32;
    (r << 16) | (g << 8) | b
}

#[derive(Clone)]
pub struct GuiAction {
    pub kind: &'static str,
}

#[derive(Clone)]
pub struct TargetChip {
    pub id: String,
    pub label: String,
    pub group: &'static str, // "primary" or "alt" (e.g. RISC-V vs Xtensa)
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
    pub focus: FocusField,
    pub hitboxes: Vec<(Rect, String)>,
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
            dark: true, // Material 3 Expressive dark looks awesome by default
            input_path: default_input.to_string(),
            output_path: default_output.to_string(),
            targets,
            selected_target: default_target,
            opt_label: opt_label.map(|s| s.to_string()),
            opt_enabled: false,
            can_run,
            status: BuildStatus::Ready,
            status_text: "READY".to_string(),
            logs: vec![
                format!("{} initialized (Material 3 Expressive UI).", title),
                "Drop a .manda file, click Browse, or edit the path and hit BUILD.".to_string(),
            ],
            mouse_x: -1,
            mouse_y: -1,
            focus: FocusField::None,
            hitboxes: Vec::new(),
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

    pub fn render(&mut self, c: &mut Canvas) {
        let p = if self.dark { DARK } else { LIGHT };
        c.clear(p.bg);
        self.hitboxes.clear();

        let mx = self.mouse_x;
        let my = self.mouse_y;

        // ---- Top App Bar (M3 Expressive container) ----
        let top_r = Rect::new(20, 16, WIN_W as i32 - 40, 66);
        c.fill_round_rect(top_r, 24.0, p.surface);

        // Brand emblem pill
        let emblem = Rect::new(36, 29, 40, 40);
        c.fill_round_rect(emblem, 14.0, p.primary);
        c.draw_text_centered(emblem, "G", 3, p.on_primary);

        c.draw_text(88, 28, &self.title, 3, p.on_surface);
        c.draw_text(88, 55, &self.subtitle, 1, p.on_surface_variant);

        // Badge pill
        let bw = c.text_width(&self.badge, 1) + 22;
        let badge_r = Rect::new(WIN_W as i32 - 148 - bw, 35, bw, 28);
        c.fill_round_rect(badge_r, 14.0, p.secondary_container);
        c.draw_text_centered(badge_r, &self.badge, 1, p.on_secondary_container);

        // Theme toggle pill
        let theme_r = Rect::new(WIN_W as i32 - 134, 33, 96, 32);
        let theme_lbl = if self.dark { "LIGHT" } else { "DARK" };
        c.draw_button(
            theme_r,
            theme_lbl,
            p.surface_high,
            p.on_surface,
            Some(p.outline),
            16.0,
            1,
            theme_r.contains(mx, my),
        );
        self.hitboxes.push((theme_r, "theme".to_string()));

        // ---- Source & Output Card ----
        let io_card = Rect::new(20, 96, WIN_W as i32 - 40, 128);
        c.fill_round_rect(io_card, 24.0, p.surface_low);

        c.draw_text(40, 112, "SOURCE (.manda)", 1, p.primary);
        let in_box = Rect::new(40, 126, WIN_W as i32 - 200, 32);
        c.fill_round_rect(in_box, 12.0, p.surface_high);
        if self.focus == FocusField::Input {
            c.stroke_round_rect(in_box, 12.0, 2.0, p.primary);
        } else {
            c.stroke_round_rect(in_box, 12.0, 1.0, p.outline);
        }
        c.draw_text_clipped(52, 137, in_box.w - 24, &self.input_path, 1, p.on_surface);
        self.hitboxes.push((in_box, "focus_in".to_string()));

        let browse_r = Rect::new(WIN_W as i32 - 148, 126, 108, 32);
        c.draw_button(
            browse_r,
            "BROWSE",
            p.primary_container,
            p.on_primary_container,
            None,
            16.0,
            1,
            browse_r.contains(mx, my),
        );
        self.hitboxes.push((browse_r, "browse".to_string()));

        c.draw_text(40, 168, "OUTPUT PATH", 1, p.primary);
        let out_box = Rect::new(40, 182, WIN_W as i32 - 200, 30);
        c.fill_round_rect(out_box, 12.0, p.surface_high);
        if self.focus == FocusField::Output {
            c.stroke_round_rect(out_box, 12.0, 2.0, p.primary);
        } else {
            c.stroke_round_rect(out_box, 12.0, 1.0, p.outline);
        }
        c.draw_text_clipped(52, 192, out_box.w - 24, &self.output_path, 1, p.on_surface);
        self.hitboxes.push((out_box, "focus_out".to_string()));

        if let Some(ref olbl) = self.opt_label {
            let opt_r = Rect::new(WIN_W as i32 - 148, 182, 108, 30);
            let (bg, fg) = if self.opt_enabled {
                (p.tertiary_container, p.on_tertiary_container)
            } else {
                (p.surface_high, p.on_surface_variant)
            };
            let prefix = if self.opt_enabled { "[X] " } else { "[ ] " };
            c.draw_button(
                opt_r,
                &format!("{}{}", prefix, olbl),
                bg,
                fg,
                Some(p.outline),
                15.0,
                1,
                opt_r.contains(mx, my),
            );
            self.hitboxes.push((opt_r, "opt".to_string()));
        }

        // ---- Targets Card (Expressive Pill Grid) ----
        let tgt_h = if self.targets.len() > 6 { 136 } else { 88 };
        let tgt_card = Rect::new(20, 238, WIN_W as i32 - 40, tgt_h);
        c.fill_round_rect(tgt_card, 24.0, p.surface_low);
        c.draw_text(40, 254, "TARGET ARCHITECTURE", 1, p.primary);

        let cols = if self.targets.len() > 7 {
            7
        } else {
            self.targets.len().max(1)
        };
        let gap = 8;
        let inner_w = (WIN_W as i32 - 80) - gap * (cols as i32 - 1);
        let chip_w = (inner_w / (cols as i32)).min(220);
        let chip_h = 34;

        for (i, t) in self.targets.iter().enumerate() {
            let row = (i / cols) as i32;
            let col = (i % cols) as i32;
            let r = Rect::new(40 + col * (chip_w + gap), 274 + row * (chip_h + 10), chip_w, chip_h);
            let selected = i == self.selected_target;
            let (bg, fg, border) = if selected {
                (p.primary, p.on_primary, None)
            } else if t.group == "alt" {
                (p.tertiary_container, p.on_tertiary_container, Some(p.outline))
            } else {
                (p.surface_high, p.on_surface, Some(p.outline))
            };
            c.draw_button(r, &t.label, bg, fg, border, 17.0, 1, r.contains(mx, my));
            self.hitboxes.push((r, format!("target:{}", i)));
        }

        // ---- Primary Expressive Actions Row ----
        let act_y = 238 + tgt_h + 16;
        let build_r = Rect::new(20, act_y, 220, 50);
        c.draw_button(
            build_r,
            "BUILD",
            p.primary,
            p.on_primary,
            None,
            18.0, // Expressive rounded-square FAB radius!
            2,
            build_r.contains(mx, my),
        );
        self.hitboxes.push((build_r, "build".to_string()));

        let check_r = Rect::new(256, act_y, 150, 50);
        c.draw_button(
            check_r,
            "CHECK",
            p.secondary_container,
            p.on_secondary_container,
            None,
            25.0,
            2,
            check_r.contains(mx, my),
        );
        self.hitboxes.push((check_r, "check".to_string()));

        if self.can_run {
            let run_r = Rect::new(422, act_y, 150, 50);
            c.draw_button(
                run_r,
                "RUN",
                p.surface_high,
                p.on_surface,
                Some(p.primary),
                25.0,
                2,
                run_r.contains(mx, my),
            );
            self.hitboxes.push((run_r, "run".to_string()));
        }

        // Status pill on the right
        let (sbg, sfg) = match self.status {
            BuildStatus::Ready => (p.surface_high, p.on_surface_variant),
            BuildStatus::Ok => (p.success_container, p.on_success_container),
            BuildStatus::Err => (p.error_container, p.on_error_container),
        };
        let status_r = Rect::new(WIN_W as i32 - 280, act_y + 7, 260, 36);
        c.fill_round_rect(status_r, 18.0, sbg);
        c.draw_text_centered(status_r, &self.status_text, 1, sfg);

        // ---- Output / Log Console Card ----
        let log_y = act_y + 66;
        let log_h = (WIN_H as i32) - log_y - 20;
        let log_r = Rect::new(20, log_y, WIN_W as i32 - 40, log_h);
        c.fill_round_rect(log_r, 24.0, p.log_bg);
        c.stroke_round_rect(log_r, 24.0, 1.0, p.outline);

        c.draw_text(40, log_y + 14, "COMPILER OUTPUT", 1, p.primary);
        let mut ly = log_y + 34;
        let max_lines = ((log_h - 46) / 14).max(1) as usize;
        for line in self.logs.iter().take(max_lines) {
            c.draw_text_clipped(40, ly, WIN_W as i32 - 80, line, 1, p.log_fg);
            ly += 14;
        }
    }

    pub fn handle_click(&mut self, x: i32, y: i32) -> Option<String> {
        self.focus = FocusField::None;
        for (r, id) in self.hitboxes.clone().iter().rev() {
            if r.contains(x, y) {
                match id.as_str() {
                    "theme" => {
                        self.dark = !self.dark;
                        return None;
                    }
                    "opt" => {
                        self.opt_enabled = !self.opt_enabled;
                        return Some("opt_changed".to_string());
                    }
                    "focus_in" => {
                        self.focus = FocusField::Input;
                        return None;
                    }
                    "focus_out" => {
                        self.focus = FocusField::Output;
                        return None;
                    }
                    s if s.starts_with("target:") => {
                        if let Ok(idx) = s[7..].parse::<usize>() {
                            if idx < self.targets.len() {
                                self.selected_target = idx;
                                return Some(format!("target_changed:{}", idx));
                            }
                        }
                        return None;
                    }
                    other => return Some(other.to_string()),
                }
            }
        }
        None
    }

    pub fn handle_char(&mut self, ch: char) {
        let target = match self.focus {
            FocusField::Input => &mut self.input_path,
            FocusField::Output => &mut self.output_path,
            FocusField::None => return,
        };
        if ch == '\x08' || ch == '\x7f' {
            target.pop();
        } else if ch >= ' ' && ch <= '~' {
            target.push(ch);
        }
    }
}

/// Clean 5x7 ASCII bitmap font.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' | 'a' if ch.is_ascii_uppercase() => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        'a' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        'b' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110],
        'c' => [0b00000, 0b00000, 0b01110, 0b10000, 0b10000, 0b10001, 0b01110],
        'd' => [0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111],
        'e' => [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        'f' => [0b00110, 0b01001, 0b01000, 0b11100, 0b01000, 0b01000, 0b01000],
        'g' => [0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b10001, 0b01110],
        'h' => [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        'i' => [0b00100, 0b00000, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        'j' => [0b00010, 0b00000, 0b00110, 0b00010, 0b00010, 0b10010, 0b01100],
        'k' => [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010],
        'l' => [0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10001, 0b10001],
        'n' => [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
        'o' => [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        'p' => [0b00000, 0b00000, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
        'q' => [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b00001],
        'r' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        's' => [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        't' => [0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110],
        'u' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'v' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'w' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010],
        'x' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'y' => [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'z' => [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        ';' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b00100, 0b01000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '\\' => [0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        '{' => [0b00010, 0b00100, 0b00100, 0b01000, 0b00100, 0b00100, 0b00010],
        '}' => [0b01000, 0b00100, 0b00100, 0b00010, 0b00100, 0b00100, 0b01000],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        '>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        '\'' => [0b00100, 0b00100, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
        '"' => [0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
        '&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '#' => [0b01010, 0b11111, 0b01010, 0b01010, 0b11111, 0b01010, 0b00000],
        '*' => [0b00000, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00000],
        '@' => [0b01110, 0b10001, 0b10111, 0b10101, 0b10110, 0b10000, 0b01110],
        ' ' => [0; 7],
        _ => [0b01110, 0b10001, 0b00010, 0b00100, 0b00000, 0b00100, 0b00000],
    }
}
