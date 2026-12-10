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
mod telemetry_export;
mod theme;
mod training_sim;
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
    theme::apply_to_egui(ctx, theme::current_mode());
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
        "PLAN_TOTAL={} PLAN_AVG={} CURRENT_TT={} CUR_AVG={} MODE={} ANY_PREV={}",
        core.plan.total_expected_tt_score,
        core.plan.expected_avg_tt_score,
        core.plan.current_team_tt_score,
        core.plan.current_avg_tt_score,
        core.plan.scenario_mode,
        core.plan.any_previous_scenario_better
    ));
    lines.push(format!(
        "SUPPORT_BONUS={:.2}% PLAN_RANK={} ({}) PLAN_OPP={:.1}% STREAK={:.1}% PLAN_MULT={:.4} CUR_RANK={} ({}) CUR_OPP={:.1}% CUR_MULT={:.4}",
        core.plan.support_bonus_pct,
        core.plan.planned_team_rank,
        core.plan.planned_team_rating,
        core.plan.opponent_bonus_pct,
        core.plan.win_streak_bonus_pct,
        core.plan.team_score_multiplier,
        core.plan.current_team_rank,
        core.plan.current_team_rating,
        core.plan.current_opponent_bonus_pct,
        core.plan.current_team_multiplier
    ));

    let mut type_counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for cp in &core.plan.categories {
        lines.push(format!(
            "CAT {}: Win={} ({}) Peak={} Avg={} WinP={}% Runners={}",
            cp.category_name_ru, cp.recommended_scenario_short, cp.scenario_score_diff, cp.total_category_score, cp.avg_category_score as i32, cp.win_prob_pct, cp.runners.len()
        ));
        for rn in &cp.runners {
            for dc in &rn.deck.cards {
                *type_counts.entry(dc.type_name.clone()).or_insert(0) += 1;
            }
            let bname = rn.deck.borrow_card.as_ref().map(|b| b.name.as_str()).unwrap_or("-");
            lines.push(format!(
                "  [{}] {} | Scen={} | Deck={} + Borrow={} | Stats={}/{}/{}/{}/{} | SP={} | Rank={} | TT={}",
                rn.slot_key,
                rn.name,
                rn.scenario_short_name,
                rn.deck.deck_pattern,
                bname,
                rn.projected_stats.get("Speed").copied().unwrap_or(0),
                rn.projected_stats.get("Stamina").copied().unwrap_or(0),
                rn.projected_stats.get("Power").copied().unwrap_or(0),
                rn.projected_stats.get("Guts").copied().unwrap_or(0),
                rn.projected_stats.get("Wit").copied().unwrap_or(0),
                rn.score_breakdown.estimated_sp_budget,
                rn.projected_rank_score,
                rn.expected_tt_score
            ));
        }
    }
    let dtype_summary: Vec<String> = type_counts.iter().map(|(k, v)| format!("{}:{}", k, v)).collect();
    lines.push(format!("DECK_TYPES={}", dtype_summary.join(", ")));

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
    let spike_list: Vec<String> = core
        .plan
        .support_lb_spikes
        .iter()
        .map(|s| format!("{}(LB{}->{}: +{}% [{}])", s.name, s.cur_lb, s.next_lb, s.jump_pct, s.highlights.join(",")))
        .collect();
    lines.push(format!("LB_SPIKES={}: {}", core.plan.support_lb_spikes.len(), spike_list.join(" | ")));
    let dead_tot: i32 = core
        .plan
        .current_team
        .categories
        .iter()
        .flat_map(|c| &c.runners)
        .map(|r| r.dead_skill_count)
        .sum();
    lines.push(format!("VET_DEAD_SKILLS={}", dead_tot));
    lines.push(format!("MULTI_SLOT_RENTALS={}", core.plan.multi_slot_rentals.len()));

    let _ = fs::write(out_path, lines.join("\n"));
    if !parity_ok {
        std::process::exit(2);
    }
}

fn build_app_icon() -> egui::IconData {
    const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
    if let Ok(img) = image::load_from_memory(LOGO_PNG) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        return egui::IconData {
            rgba: rgba.into_raw(),
            width,
            height,
        };
    }
    egui::IconData {
        rgba: vec![33, 149, 68, 255],
        width: 1,
        height: 1,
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
