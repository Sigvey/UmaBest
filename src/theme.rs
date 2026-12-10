use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn from_str(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("light") {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

static CURRENT_THEME: AtomicU8 = AtomicU8::new(0);

pub fn set_mode(mode: ThemeMode) {
    let val = match mode {
        ThemeMode::Dark => 0,
        ThemeMode::Light => 1,
    };
    CURRENT_THEME.store(val, Ordering::Relaxed);
}

pub fn current_mode() -> ThemeMode {
    if CURRENT_THEME.load(Ordering::Relaxed) == 1 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub mode: ThemeMode,

    // Surfaces
    pub panel_bg: Color32,
    pub topbar_bg: Color32,
    pub card_bg: Color32,
    pub subcard_bg: Color32,
    pub inset_bg: Color32,
    pub modal_bg: Color32,
    pub popover_bg: Color32,
    pub log_bg: Color32,
    pub backdrop: Color32,
    pub borrow_card_bg: Color32,
    pub selected_card_bg: Color32,
    pub drop_idle_bg: Color32,
    pub drop_ok_bg: Color32,
    pub drop_hover_bg: Color32,
    pub placeholder_bg: Color32,

    // Borders
    pub border: Color32,
    pub border_strong: Color32,
    pub placeholder_border: Color32,
    pub drop_idle_border: Color32,

    // Text
    pub text_primary: Color32,
    pub text_body: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub log_text: Color32,
    pub uql_text: Color32,
    pub link_text: Color32,
    pub link_text_alt: Color32,

    // Primary Green Accent (#219544)
    pub accent_green: Color32,
    pub accent_green_hover: Color32,
    pub accent_green_text: Color32,
    pub accent_green_btn_fg: Color32,
    pub accent_green_soft_bg: Color32,
    pub accent_green_soft_border: Color32,
    pub accent_green_pill_bg: Color32,

    // Secondary Crimson Accent (#A23F3C)
    pub accent_red: Color32,
    pub accent_red_hover: Color32,
    pub accent_red_text: Color32,
    pub accent_red_btn_fg: Color32,
    pub accent_red_soft_bg: Color32,
    pub accent_red_soft_border: Color32,
    pub accent_red_pill_bg: Color32,

    // Danger / Error
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub danger_fg: Color32,
    pub error_text: Color32,

    // Semantic Pills
    pub pill_neutral_bg: Color32,
    pub pill_neutral_fg: Color32,
    pub pill_blue_bg: Color32,
    pub pill_blue_fg: Color32,
    pub pill_pink_bg: Color32,
    pub pill_pink_fg: Color32,
    pub pill_purple_bg: Color32,
    pub pill_purple_fg: Color32,

    // Interactive Controls
    pub btn_sec_bg: Color32,
    pub btn_sec_border: Color32,
    pub btn_sec_fg: Color32,
    pub tab_active_bg: Color32,
    pub tab_active_fg: Color32,
    pub tab_active_border: Color32,
    pub tab_inactive_bg: Color32,
    pub tab_inactive_fg: Color32,
    pub tab_inactive_border: Color32,
    pub copy_chip_bg: Color32,
    pub copy_chip_border: Color32,
    pub copy_chip_fg: Color32,
    pub skill_chip_bg: Color32,
    pub skill_chip_hover: Color32,
    pub skill_chip_border: Color32,
    pub skill_chip_fg: Color32,
    pub progress_fill: Color32,
    pub progress_fill_alt: Color32,
    pub progress_track_bg: Color32,
    pub progress_border: Color32,
    pub progress_text: Color32,
}

impl Palette {
    pub fn apt_color(&self, letter: &str) -> Color32 {
        match self.mode {
            ThemeMode::Dark => match letter {
                "S" => Color32::from_rgb(232, 135, 132),
                "A" => Color32::from_rgb(240, 118, 128),
                "B" => Color32::from_rgb(232, 130, 185),
                "C" => Color32::from_rgb(88, 214, 126),
                "D" => Color32::from_rgb(110, 175, 245),
                _ => Color32::from_rgb(120, 134, 148),
            },
            ThemeMode::Light => match letter {
                "S" => Color32::from_rgb(162, 63, 60),
                "A" => Color32::from_rgb(178, 52, 66),
                "B" => Color32::from_rgb(148, 55, 118),
                "C" => Color32::from_rgb(33, 149, 68),
                "D" => Color32::from_rgb(37, 99, 175),
                _ => Color32::from_rgb(115, 99, 95),
            },
        }
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

pub const DARK_PALETTE: Palette = Palette {
    mode: ThemeMode::Dark,

    panel_bg: Color32::from_rgb(11, 17, 22),
    topbar_bg: Color32::from_rgb(14, 21, 28),
    card_bg: Color32::from_rgb(18, 27, 35),
    subcard_bg: Color32::from_rgb(14, 22, 29),
    inset_bg: Color32::from_rgb(9, 15, 20),
    modal_bg: Color32::from_rgb(13, 20, 27),
    popover_bg: Color32::from_rgb(12, 20, 28),
    log_bg: Color32::from_rgb(7, 11, 15),
    backdrop: rgba(4, 8, 13, 178),
    borrow_card_bg: Color32::from_rgb(32, 20, 21),
    selected_card_bg: Color32::from_rgb(14, 32, 21),
    drop_idle_bg: Color32::from_rgb(10, 16, 22),
    drop_ok_bg: Color32::from_rgb(15, 34, 22),
    drop_hover_bg: Color32::from_rgb(19, 48, 29),
    placeholder_bg: Color32::from_rgb(18, 28, 38),

    border: Color32::from_rgb(31, 46, 61),
    border_strong: Color32::from_rgb(45, 66, 88),
    placeholder_border: Color32::from_rgb(33, 49, 64),
    drop_idle_border: Color32::from_rgb(56, 82, 108),

    text_primary: Color32::WHITE,
    text_body: Color32::from_rgb(226, 232, 240),
    text_secondary: Color32::from_rgb(180, 194, 208),
    text_muted: Color32::from_rgb(140, 159, 179),
    log_text: Color32::from_rgb(134, 227, 165),
    uql_text: Color32::from_rgb(134, 227, 165),
    link_text: Color32::from_rgb(88, 214, 126),
    link_text_alt: Color32::from_rgb(125, 211, 252),

    accent_green: Color32::from_rgb(33, 149, 68),
    accent_green_hover: Color32::from_rgb(50, 184, 90),
    accent_green_text: Color32::from_rgb(88, 214, 126),
    accent_green_btn_fg: Color32::WHITE,
    accent_green_soft_bg: rgba(33, 149, 68, 30),
    accent_green_soft_border: rgba(33, 149, 68, 120),
    accent_green_pill_bg: Color32::from_rgb(18, 52, 29),

    accent_red: Color32::from_rgb(162, 63, 60),
    accent_red_hover: Color32::from_rgb(199, 88, 84),
    accent_red_text: Color32::from_rgb(232, 135, 132),
    accent_red_btn_fg: Color32::WHITE,
    accent_red_soft_bg: rgba(162, 63, 60, 32),
    accent_red_soft_border: rgba(162, 63, 60, 130),
    accent_red_pill_bg: Color32::from_rgb(64, 26, 26),

    danger_bg: Color32::from_rgb(76, 26, 26),
    danger_border: Color32::from_rgb(162, 63, 60),
    danger_fg: Color32::from_rgb(254, 202, 202),
    error_text: Color32::from_rgb(252, 165, 165),

    pill_neutral_bg: Color32::from_rgb(30, 41, 52),
    pill_neutral_fg: Color32::from_rgb(226, 232, 240),
    pill_blue_bg: Color32::from_rgb(20, 46, 68),
    pill_blue_fg: Color32::from_rgb(125, 211, 252),
    pill_pink_bg: Color32::from_rgb(66, 26, 48),
    pill_pink_fg: Color32::from_rgb(249, 168, 212),
    pill_purple_bg: Color32::from_rgb(46, 33, 74),
    pill_purple_fg: Color32::from_rgb(221, 214, 254),

    btn_sec_bg: Color32::from_rgb(24, 38, 52),
    btn_sec_border: Color32::from_rgb(45, 66, 86),
    btn_sec_fg: Color32::from_rgb(226, 232, 240),
    tab_active_bg: Color32::from_rgb(18, 46, 28),
    tab_active_fg: Color32::from_rgb(88, 214, 126),
    tab_active_border: Color32::from_rgb(33, 149, 68),
    tab_inactive_bg: Color32::from_rgb(20, 31, 42),
    tab_inactive_fg: Color32::from_rgb(180, 194, 208),
    tab_inactive_border: Color32::from_rgb(36, 54, 71),
    copy_chip_bg: Color32::from_rgb(19, 34, 48),
    copy_chip_border: Color32::from_rgb(43, 68, 92),
    copy_chip_fg: Color32::from_rgb(147, 197, 253),
    skill_chip_bg: rgba(255, 255, 255, 18),
    skill_chip_hover: rgba(255, 255, 255, 34),
    skill_chip_border: rgba(255, 255, 255, 42),
    skill_chip_fg: Color32::from_rgb(226, 232, 240),
    progress_fill: Color32::from_rgb(42, 186, 86),
    progress_fill_alt: Color32::from_rgb(214, 88, 84),
    progress_track_bg: Color32::from_rgb(24, 38, 50),
    progress_border: Color32::from_rgb(64, 96, 122),
    progress_text: Color32::from_rgb(244, 248, 252),
};

pub const LIGHT_PALETTE: Palette = Palette {
    mode: ThemeMode::Light,

    panel_bg: Color32::from_rgb(230, 205, 190),      // #E6CDBE
    topbar_bg: Color32::from_rgb(216, 185, 166),
    card_bg: Color32::from_rgb(239, 224, 214),
    subcard_bg: Color32::from_rgb(230, 205, 190),    // #E6CDBE
    inset_bg: Color32::from_rgb(217, 188, 170),
    modal_bg: Color32::from_rgb(237, 224, 215),
    popover_bg: Color32::from_rgb(242, 229, 220),
    log_bg: Color32::from_rgb(223, 197, 180),
    backdrop: rgba(66, 55, 55, 145),
    borrow_card_bg: Color32::from_rgb(220, 192, 175),
    selected_card_bg: Color32::from_rgb(214, 184, 166),
    drop_idle_bg: Color32::from_rgb(222, 193, 175),
    drop_ok_bg: Color32::from_rgb(213, 181, 162),
    drop_hover_bg: Color32::from_rgb(204, 169, 148),
    placeholder_bg: Color32::from_rgb(217, 188, 170),

    border: Color32::from_rgb(191, 161, 144),
    border_strong: Color32::from_rgb(138, 113, 102),
    placeholder_border: Color32::from_rgb(168, 139, 123),
    drop_idle_border: Color32::from_rgb(138, 113, 102),

    text_primary: Color32::from_rgb(66, 55, 55),     // #423737
    text_body: Color32::from_rgb(66, 55, 55),        // #423737
    text_secondary: Color32::from_rgb(94, 78, 76),
    text_muted: Color32::from_rgb(122, 101, 98),
    log_text: Color32::from_rgb(66, 55, 55),
    uql_text: Color32::from_rgb(33, 149, 68),
    link_text: Color32::from_rgb(33, 149, 68),
    link_text_alt: Color32::from_rgb(66, 55, 55),

    accent_green: Color32::from_rgb(33, 149, 68),    // #219544
    accent_green_hover: Color32::from_rgb(26, 122, 55),
    accent_green_text: Color32::from_rgb(25, 118, 52),
    accent_green_btn_fg: Color32::WHITE,
    accent_green_soft_bg: Color32::from_rgb(223, 197, 180),
    accent_green_soft_border: Color32::from_rgb(66, 55, 55),
    accent_green_pill_bg: Color32::from_rgb(215, 188, 170),

    accent_red: Color32::from_rgb(162, 63, 60),      // #A23F3C
    accent_red_hover: Color32::from_rgb(138, 50, 47),
    accent_red_text: Color32::from_rgb(142, 46, 43),
    accent_red_btn_fg: Color32::WHITE,
    accent_red_soft_bg: Color32::from_rgb(223, 194, 178),
    accent_red_soft_border: Color32::from_rgb(162, 63, 60),
    accent_red_pill_bg: Color32::from_rgb(217, 184, 166),

    danger_bg: Color32::from_rgb(223, 192, 176),
    danger_border: Color32::from_rgb(162, 63, 60),
    danger_fg: Color32::from_rgb(122, 33, 30),
    error_text: Color32::from_rgb(153, 27, 27),

    pill_neutral_bg: Color32::from_rgb(216, 190, 174),
    pill_neutral_fg: Color32::from_rgb(66, 55, 55),
    pill_blue_bg: Color32::from_rgb(214, 187, 171),
    pill_blue_fg: Color32::from_rgb(66, 55, 55),
    pill_pink_bg: Color32::from_rgb(219, 190, 174),
    pill_pink_fg: Color32::from_rgb(66, 55, 55),
    pill_purple_bg: Color32::from_rgb(214, 185, 169),
    pill_purple_fg: Color32::from_rgb(66, 55, 55),

    btn_sec_bg: Color32::from_rgb(222, 195, 178),
    btn_sec_border: Color32::from_rgb(125, 104, 97),
    btn_sec_fg: Color32::from_rgb(66, 55, 55),
    tab_active_bg: Color32::from_rgb(66, 55, 55),     // #423737
    tab_active_fg: Color32::from_rgb(245, 234, 226),
    tab_active_border: Color32::from_rgb(66, 55, 55),
    tab_inactive_bg: Color32::from_rgb(222, 195, 178),
    tab_inactive_fg: Color32::from_rgb(66, 55, 55),
    tab_inactive_border: Color32::from_rgb(168, 139, 123),
    copy_chip_bg: Color32::from_rgb(66, 55, 55),
    copy_chip_border: Color32::from_rgb(66, 55, 55),
    copy_chip_fg: Color32::from_rgb(242, 228, 218),
    skill_chip_bg: Color32::from_rgb(222, 195, 178),
    skill_chip_hover: Color32::from_rgb(206, 174, 154),
    skill_chip_border: Color32::from_rgb(138, 115, 106),
    skill_chip_fg: Color32::from_rgb(66, 55, 55),
    progress_fill: Color32::from_rgb(33, 149, 68),
    progress_fill_alt: Color32::from_rgb(162, 63, 60),
    progress_track_bg: Color32::from_rgb(66, 55, 55),  // #423737
    progress_border: Color32::from_rgb(66, 55, 55),
    progress_text: Color32::from_rgb(245, 234, 226),
};

pub fn style_pill_colors(style_id: i32) -> (Color32, Color32) {
    match current_mode() {
        ThemeMode::Dark => match style_id {
            1 => (Color32::from_rgb(24, 58, 104), Color32::from_rgb(147, 197, 253)),
            2 => (Color32::from_rgb(20, 76, 46), Color32::from_rgb(110, 231, 150)),
            3 => (Color32::from_rgb(104, 58, 16), Color32::from_rgb(253, 186, 116)),
            _ => (Color32::from_rgb(68, 36, 112), Color32::from_rgb(216, 180, 254)),
        },
        ThemeMode::Light => match style_id {
            1 => (Color32::from_rgb(30, 104, 176), Color32::WHITE),
            2 => (Color32::from_rgb(33, 149, 68), Color32::WHITE),
            3 => (Color32::from_rgb(186, 96, 18), Color32::WHITE),
            _ => (Color32::from_rgb(116, 58, 168), Color32::WHITE),
        },
    }
}

pub fn palette() -> Palette {
    match current_mode() {
        ThemeMode::Dark => DARK_PALETTE,
        ThemeMode::Light => LIGHT_PALETTE,
    }
}

pub fn apply_to_egui(ctx: &egui::Context, mode: ThemeMode) {
    let p = match mode {
        ThemeMode::Dark => DARK_PALETTE,
        ThemeMode::Light => LIGHT_PALETTE,
    };

    let mut style = (*ctx.style()).clone();
    let mut v = match mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };

    v.panel_fill = p.panel_bg;
    v.window_fill = p.modal_bg;
    v.extreme_bg_color = p.inset_bg;
    v.faint_bg_color = p.subcard_bg;
    v.code_bg_color = p.log_bg;
    v.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.window_corner_radius = CornerRadius::same(12);

    v.widgets.noninteractive.bg_fill = p.card_bg;
    v.widgets.noninteractive.weak_bg_fill = p.card_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_body);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    v.widgets.inactive.bg_fill = p.btn_sec_bg;
    v.widgets.inactive.weak_bg_fill = p.subcard_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.btn_sec_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_body);
    v.widgets.inactive.corner_radius = CornerRadius::same(7);

    v.widgets.hovered.bg_fill = match mode {
        ThemeMode::Dark => Color32::from_rgb(32, 49, 66),
        ThemeMode::Light => Color32::from_rgb(213, 183, 164),
    };
    v.widgets.hovered.weak_bg_fill = v.widgets.hovered.bg_fill;
    v.widgets.hovered.bg_stroke = match mode {
        ThemeMode::Dark => Stroke::new(1.0_f32, p.accent_green_hover),
        ThemeMode::Light => Stroke::new(1.0_f32, Color32::from_rgb(66, 55, 55)),
    };
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.hovered.corner_radius = CornerRadius::same(7);
    v.widgets.hovered.expansion = 0.0_f32;

    v.widgets.active.bg_fill = p.tab_active_bg;
    v.widgets.active.weak_bg_fill = p.tab_active_bg;
    v.widgets.active.bg_stroke = match mode {
        ThemeMode::Dark => Stroke::new(1.0_f32, p.accent_green),
        ThemeMode::Light => Stroke::new(1.0_f32, Color32::from_rgb(66, 55, 55)),
    };
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.tab_active_fg);
    v.widgets.active.corner_radius = CornerRadius::same(7);
    v.widgets.active.expansion = 0.0_f32;

    v.widgets.open.bg_fill = p.btn_sec_bg;
    v.widgets.open.weak_bg_fill = p.btn_sec_bg;
    v.widgets.open.bg_stroke = match mode {
        ThemeMode::Dark => Stroke::new(1.0_f32, p.accent_green),
        ThemeMode::Light => Stroke::new(1.0_f32, Color32::from_rgb(66, 55, 55)),
    };
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.open.corner_radius = CornerRadius::same(7);

    v.selection.bg_fill = match mode {
        ThemeMode::Dark => p.accent_green_soft_bg,
        ThemeMode::Light => Color32::from_rgb(201, 167, 147),
    };
    v.selection.stroke = match mode {
        ThemeMode::Dark => Stroke::new(1.0_f32, p.accent_green),
        ThemeMode::Light => Stroke::new(1.0_f32, Color32::from_rgb(66, 55, 55)),
    };
    v.override_text_color = Some(p.text_body);

    style.visuals = v;
    style.spacing.button_padding = Vec2::new(11.0, 5.5);
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.window_margin = Margin::same(14);
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    let pref = match mode {
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::Light => egui::ThemePreference::Light,
    };
    ctx.set_theme(pref);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}
