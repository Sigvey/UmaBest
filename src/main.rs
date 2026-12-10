#![windows_subsystem = "windows"]

mod affinity;
mod deck_opt;
mod friend_audit;
mod http_native;
mod i18n;
mod img_cache;
mod master_db;
mod models;
mod optimizer;
mod parent_opt;
mod score_engine;
mod skill_desc;
mod skill_eval;
mod sqlite_native;
mod ui;
mod umadump_loader;
mod umadump_runner;
mod umamoe;

use eframe::egui;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use ui::{AppCore, UmaBestApp};

fn resolve_app_dir() -> PathBuf {
    let mut exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if !exe_dir.join("umadump").is_dir() && !exe_dir.join("umabest_config.json").is_file() {
        let mut probe = exe_dir.clone();
        for _ in 0..4 {
            if let Some(parent) = probe.parent() {
                if parent.join("umadump").is_dir() || parent.join("umabest_config.json").is_file() {
                    exe_dir = parent.to_path_buf();
                    break;
                }
                probe = parent.to_path_buf();
            } else {
                break;
            }
        }
    }
    exe_dir
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(segoe_bytes) = fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoeui".to_owned(), Arc::new(egui::FontData::from_owned(segoe_bytes)));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "segoeui".to_owned());
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "segoeui".to_owned());
    }
    if let Ok(sym_bytes) = fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts
            .font_data
            .insert("seguisym".to_owned(), Arc::new(egui::FontData::from_owned(sym_bytes)));
        let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
        let insert_idx = prop.len().min(1);
        prop.insert(insert_idx, "seguisym".to_owned());
        let mono = fonts.families.entry(egui::FontFamily::Monospace).or_default();
        let m_idx = mono.len().min(1);
        mono.insert(m_idx, "seguisym".to_owned());
    }
    ctx.set_fonts(fonts);
}

fn configure_theme(ctx: &egui::Context) {
    use egui::{Color32, CornerRadius, Margin, Stroke, Vec2};
    let mut style = (*ctx.style()).clone();
    let mut v = egui::Visuals::dark();

    v.panel_fill = Color32::from_rgb(11, 17, 22);
    v.window_fill = Color32::from_rgb(14, 21, 28);
    v.extreme_bg_color = Color32::from_rgb(9, 14, 19);
    v.faint_bg_color = Color32::from_rgb(16, 25, 34);
    v.code_bg_color = Color32::from_rgb(9, 15, 21);
    v.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(42, 62, 82));
    v.window_corner_radius = CornerRadius::same(12);

    v.widgets.noninteractive.bg_fill = Color32::from_rgb(18, 27, 35);
    v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(18, 27, 35);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(31, 46, 61));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(226, 232, 240));
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    v.widgets.inactive.bg_fill = Color32::from_rgb(24, 36, 48);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(22, 34, 46);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(45, 64, 84));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(226, 232, 240));
    v.widgets.inactive.corner_radius = CornerRadius::same(7);

    v.widgets.hovered.bg_fill = Color32::from_rgb(32, 49, 66);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(32, 49, 66);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(52, 211, 153));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(7);
    v.widgets.hovered.expansion = 0.0_f32;

    v.widgets.active.bg_fill = Color32::from_rgb(18, 52, 44);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(18, 52, 44);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(16, 185, 129));
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(7);
    v.widgets.active.expansion = 0.0_f32;

    v.widgets.open.bg_fill = Color32::from_rgb(28, 43, 58);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(28, 43, 58);
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(52, 211, 153));
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.open.corner_radius = CornerRadius::same(7);

    v.selection.bg_fill = Color32::from_rgba_unmultiplied(16, 185, 129, 75);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(52, 211, 153));
    v.override_text_color = Some(Color32::from_rgb(226, 232, 240));

    style.visuals = v;
    style.spacing.button_padding = Vec2::new(11.0, 5.5);
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.window_margin = Margin::same(14);
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

fn run_self_test(out_path: &str, app_dir: PathBuf) {
    let sw = Instant::now();
    let core = AppCore::load_from_disk(app_dir);
    let elapsed_ms = sw.elapsed().as_millis();

    let mut lines = Vec::new();
    let parity_ok = match i18n::verify_builtin_parity() {
        Ok(cnt) => {
            lines.push(format!("I18N_PARITY=OK ({} keys)", cnt));
            true
        }
        Err(errs) => {
            lines.push(format!("I18N_PARITY=FAIL {}", errs.join(" | ")));
            false
        }
    };
    lines.push(format!("ELAPSED_MS={}", elapsed_ms));
    lines.push(format!("MASTER_LOADED={} MSG={}", core.master.is_loaded, core.master.load_message));
    lines.push(format!(
        "ACCOUNT_LOADED={} CARDS={} SUPPORTS={} VETS={} FRIENDS={}",
        core.account.is_loaded,
        core.account.owned_cards.len(),
        core.account.owned_supports.len(),
        core.account.veterans.len(),
        core.account.following_friends.len()
    ));
    lines.push(format!(
        "PLAN_TOTAL={} CURRENT_TT={} MODE={} ANY_PREV={}",
        core.plan.total_expected_tt_score,
        core.plan.current_team_tt_score,
        core.plan.scenario_mode,
        core.plan.any_previous_scenario_better
    ));

    for cp in &core.plan.categories {
        lines.push(format!(
            "CAT {}: Win={} ({}) Total={} Runners={}",
            cp.category_name_ru, cp.recommended_scenario_short, cp.scenario_score_diff, cp.total_category_score, cp.runners.len()
        ));
        for rn in &cp.runners {
            let bname = rn.deck.borrow_card.as_ref().map(|b| b.name.as_str()).unwrap_or("-");
            lines.push(format!(
                "  [{}] {} | Scen={} | Deck={} + Borrow={} | TT={}",
                rn.slot_key, rn.name, rn.scenario_short_name, rn.deck.deck_pattern, bname, rn.expected_tt_score
            ));
        }
    }

    if let Some(first_run) = core.plan.categories.first().and_then(|c| c.runners.first()) {
        if let Some(sk) = first_run.recommended_skills.first() {
            lines.push(format!(
                "SAMPLE_SKILL: {} | Icon={} | Type={} | Effects={} | Cond={} | Human={} | InGame={}",
                sk.name, sk.icon_id, sk.skill_type_label, sk.effects_text, sk.conditions_text, sk.human_description, sk.description
            ));
        }
        if let Some(dk) = first_run.deck.cards.first().and_then(|c| c.key_skill_tiers.first()) {
            lines.push(format!("SAMPLE_DECK_SKILL: {} | Icon={} | Human={}", dk.name, dk.icon_id, dk.human_description));
        }
    }

    lines.push(format!(
        "FRIEND_AUDIT: Total={} Ess={} Use={} Dup={} Out={}",
        core.plan.friend_audit_summary.total_following,
        core.plan.friend_audit_summary.keep_essential,
        core.plan.friend_audit_summary.keep_useful,
        core.plan.friend_audit_summary.duplicate_count,
        core.plan.friend_audit_summary.outdated_count
    ));

    let _ = fs::write(out_path, lines.join("\n"));
    if !parity_ok {
        std::process::exit(2);
    }
}

fn build_app_icon() -> egui::IconData {
    let size = 64_u32;
    let mut rgba = vec![0_u8; (size * size * 4) as usize];
    let r_corner = 14.0_f32;
    let half = 31.5_f32;

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - half).abs() - (half - r_corner);
            let dy = (y as f32 - half).abs() - (half - r_corner);
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.min(0.0).max(dy.min(0.0)) - r_corner;
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 0.5 {
                let alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                // Border accent in slightly brighter emerald
                let (r, g, b) = if dist > -2.0 { (52_u8, 211_u8, 153_u8) } else { (16_u8, 185_u8, 129_u8) };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = alpha;
            }
        }
    }

    // Draw crisp dark monogram "UB" on center 64x64 grid (each bitmap cell = 4x4 px)
    let u_bm: [&str; 7] = [
        "10001",
        "10001",
        "10001",
        "10001",
        "10001",
        "10001",
        "01110",
    ];
    let b_bm: [&str; 7] = [
        "11110",
        "10001",
        "10001",
        "11110",
        "10001",
        "10001",
        "11110",
    ];
    let mut paint_glyph = |bm: &[&str], ox: usize, oy: usize| {
        for (ry, row) in bm.iter().enumerate() {
            for (rx, ch) in row.bytes().enumerate() {
                if ch == b'1' {
                    for py in 0..4 {
                        for px in 0..4 {
                            let gx = ox + rx * 4 + px;
                            let gy = oy + ry * 4 + py;
                            if gx < size as usize && gy < size as usize {
                                let idx = (gy * size as usize + gx) * 4;
                                rgba[idx] = 6;
                                rgba[idx + 1] = 33;
                                rgba[idx + 2] = 25;
                                rgba[idx + 3] = 255;
                            }
                        }
                    }
                }
            }
        }
    };
    paint_glyph(&u_bm, 10, 18);
    paint_glyph(&b_bm, 34, 18);

    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

fn main() {
    let app_dir = resolve_app_dir();
    ui::init_i18n_early(&app_dir);
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--self-test" {
        run_self_test(&args[2], app_dir);
        return;
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 920.0])
            .with_min_inner_size([1024.0, 680.0])
            .with_icon(Arc::new(build_app_icon()))
            .with_title(i18n::t("app.window_title")),
        ..Default::default()
    };

    let _ = eframe::run_native(
        "UmaBest",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            configure_theme(&cc.egui_ctx);
            Ok(Box::new(UmaBestApp::new(app_dir, cc.egui_ctx.clone())))
        }),
    );
}
