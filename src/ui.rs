use crate::affinity::AffinityCalculator;
use crate::i18n;
use crate::img_cache::{ImageCache, ImageKey};
use crate::master_db::load_master_db;
use crate::models::*;
use crate::optimizer::{build_optimal_plan, build_optimal_plan_with_progress, simulate_what_if_build, OptProgress};
use crate::score_engine::compute_total_team_multiplier;
use crate::telemetry_export::{
    build_calibration_report, parse_score_input, serialize_calibration_report, suggested_calibration_filename,
    CalibrationFeedback,
};
use crate::theme::{self, ThemeMode};
use crate::umadump_loader::load_account;
use crate::umadump_runner::UmadumpRunner;
use crate::umamoe::{UmaMoeClient, UmaMoeSearchFilter};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Plan,
    Current,
    Friends,
    Account,
    Dump,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountSubTab {
    Cards,
    Supports,
    Veterans,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModalSubTab {
    Deck,
    Skills,
    Legacy,
}

pub enum BgMsg {
    KeyTested { ok: bool, msg: String },
    SlotSearched { slot_key: String, cands: Vec<UmaMoeCandidate>, msg: String },
    SupportSearched { sc_id: i32, holders: Vec<SupportHolderRow>, msg: String },
    BatchProgress { done: usize, total: usize, msg: String },
    BatchFinished { updates: Vec<(String, Vec<UmaMoeCandidate>)>, msg: String },
    EnrichProgress { done: usize, total: usize, msg: String },
    EnrichFinished { updates: HashMap<i64, UmaMoeCandidate>, msg: String },
    RecalcProgress { run_id: u64, prog: OptProgress },
    RecalcFinished { run_id: u64, plan: TeamTrialsPlan },
}

pub struct AppCore {
    pub app_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub config_path: PathBuf,
    pub config_existed: bool,
    pub config: AppConfig,
    pub master: Arc<MasterData>,
    pub account: AccountData,
    pub umamoe: Arc<UmaMoeClient>,
    pub dumper: UmadumpRunner,
    pub slot_rental_cache: HashMap<String, Vec<UmaMoeCandidate>>,
    pub friend_enrichment_cache: HashMap<i64, UmaMoeCandidate>,
    pub plan: TeamTrialsPlan,
}

impl AppCore {
    fn load_inner(app_dir: PathBuf, compute_plan: bool) -> Self {
        let data_root = resolve_data_root(&app_dir);
        let portable_cfg = app_dir.join("umabest_config.json");
        let (config_path, config_existed) = if portable_cfg.is_file() {
            (portable_cfg, true)
        } else {
            let p = data_root.join("umabest_config.json");
            let existed = p.is_file();
            (p, existed)
        };
        let config = load_or_create_config(&config_path);
        i18n::init(&app_dir, &data_root, &config.language);
        theme::set_mode(ThemeMode::from_str(&config.theme));

        let cache_dir = data_root.join("cache");
        let _ = fs::create_dir_all(&cache_dir);
        migrate_legacy_cache(&app_dir.join("cache"), &cache_dir);

        let umamoe = Arc::new(UmaMoeClient::new(&cache_dir));
        let slot_rental_cache = umamoe.load_slot_cache();
        let friend_enrichment_cache = umamoe.load_friend_enrichment_cache();

        let umadump_dir = resolve_umadump_dir(&config, &app_dir);
        let umadump_exe = UmadumpRunner::find_umadump_exe(&config.umadump_exe_path, &app_dir);
        let dumper = UmadumpRunner::new(umadump_exe, umadump_dir.to_string_lossy().into_owned());

        let master = Arc::new(load_master_db(&config.master_db_path, &app_dir));
        let mut account = load_account(&umadump_dir, &master);
        apply_friend_enrichments(&mut account, &friend_enrichment_cache);
        sort_account_collections(&mut account);
        let plan = if compute_plan {
            let mut affinity = AffinityCalculator::new(&master);
            build_optimal_plan(&master, &mut affinity, &account, &config, &slot_rental_cache)
        } else {
            TeamTrialsPlan::default()
        };

        Self {
            app_dir,
            cache_dir,
            config_path,
            config_existed,
            config,
            master,
            account,
            umamoe,
            dumper,
            slot_rental_cache,
            friend_enrichment_cache,
            plan,
        }
    }

    pub fn load_from_disk(app_dir: PathBuf) -> Self {
        Self::load_inner(app_dir, true)
    }

    pub fn load_from_disk_fast(app_dir: PathBuf) -> Self {
        Self::load_inner(app_dir, false)
    }

    pub fn save_config(&self) {
        if let Some(parent) = self.config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&self.config) {
            let _ = fs::write(&self.config_path, json);
        }
    }

    pub fn reload_data_only(&mut self, reload_master: bool) {
        if reload_master {
            self.master = Arc::new(load_master_db(&self.config.master_db_path, &self.app_dir));
        }
        let umadump_dir = resolve_umadump_dir(&self.config, &self.app_dir);
        let umadump_exe = UmadumpRunner::find_umadump_exe(&self.config.umadump_exe_path, &self.app_dir);
        self.dumper
            .update_paths(umadump_exe, umadump_dir.to_string_lossy().into_owned());
        self.account = load_account(&umadump_dir, &self.master);
        apply_friend_enrichments(&mut self.account, &self.friend_enrichment_cache);
        sort_account_collections(&mut self.account);
    }
}

fn resolve_data_root(app_dir: &Path) -> PathBuf {
    if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app).join("UmaBest");
        if fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    app_dir.to_path_buf()
}

fn migrate_legacy_cache(old_cache_dir: &Path, new_cache_dir: &Path) {
    if !old_cache_dir.is_dir() || old_cache_dir == new_cache_dir {
        return;
    }
    for fname in ["umamoe_cache.json", "friends_umamoe_cache.json"] {
        let src = old_cache_dir.join(fname);
        let dst = new_cache_dir.join(fname);
        if src.is_file() && !dst.is_file() {
            let _ = fs::copy(&src, &dst);
        }
    }
}

fn load_or_create_config(path: &Path) -> AppConfig {
    if let Ok(txt) = fs::read_to_string(path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&txt) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn init_i18n_early(app_dir: &Path) {
    let data_root = resolve_data_root(app_dir);
    let portable_cfg = app_dir.join("umabest_config.json");
    let config_path = if portable_cfg.is_file() {
        portable_cfg
    } else {
        data_root.join("umabest_config.json")
    };
    let cfg = load_or_create_config(&config_path);
    i18n::init(app_dir, &data_root, &cfg.language);
    theme::set_mode(ThemeMode::from_str(&cfg.theme));
}

fn resolve_umadump_dir(config: &AppConfig, app_dir: &Path) -> PathBuf {
    let fallback = app_dir.join("umadump");
    let cfg = config.umadump_dir.trim();
    if !cfg.is_empty() {
        let p = PathBuf::from(cfg);
        if p.is_dir() || !fallback.is_dir() {
            return p;
        }
    }
    fallback
}

fn sort_account_collections(acc: &mut AccountData) {
    acc.owned_supports.sort_by(|a, b| b.general_score.total_cmp(&a.general_score));
    acc.veterans.sort_by(|a, b| b.rank_score.cmp(&a.rank_score));
}

fn apply_friend_enrichments(acc: &mut AccountData, cache: &HashMap<i64, UmaMoeCandidate>) {
    for ff in &mut acc.following_friends {
        let Some(uc) = cache.get(&ff.viewer_id) else { continue };
        ff.is_enriched_from_uma_moe = true;
        ff.left_card_id = uc.left_card_id;
        ff.left_chara_id = uc.left_chara_id;
        ff.left_name = uc.left_name.clone();
        ff.right_card_id = uc.right_card_id;
        ff.right_chara_id = uc.right_chara_id;
        ff.right_name = uc.right_name.clone();
        ff.lineage_win_count = uc.win_count;
        ff.lineage_white_count = uc.white_count;
        ff.lineage_blue_spark_ids = uc.blue_spark_ids.clone();
        ff.lineage_pink_spark_ids = uc.pink_spark_ids.clone();
        ff.lineage_blue_tags = uc.blue_tags.clone();
        ff.lineage_pink_tags = uc.pink_tags.clone();
        ff.main_win_saddles = uc.main_win_saddles.clone();
        ff.left_win_saddles = uc.left_win_saddles.clone();
        ff.right_win_saddles = uc.right_win_saddles.clone();
    }
}

pub struct UmaBestApp {
    core: AppCore,
    img_cache: ImageCache,
    logo_tex: Option<egui::TextureHandle>,
    active_tab: ActiveTab,
    acc_subtab: AccountSubTab,
    modal_slot_key: Option<String>,
    modal_subtab: ModalSubTab,
    plan_compact_mode: bool,
    show_top3_upgrades: bool,
    rental_expanded: bool,
    selected_skill_id: Option<i32>,
    selected_skill_anchor: Option<egui::Rect>,
    skill_popup_height: f32,
    modal_vet_key: Option<(usize, usize)>,
    vet_selected_skill_id: Option<i32>,
    vet_selected_skill_anchor: Option<egui::Rect>,
    show_lb_spikes_popup: bool,
    lb_popup_anchor: Option<egui::Rect>,
    lb_popup_height: f32,
    whatif_style: Option<i32>,
    whatif_swaps: HashMap<usize, (i32, bool)>,
    whatif_cache: Option<WhatIfBuildResult>,
    whatif_picker_slot: Option<usize>,
    whatif_picker_search: String,
    umamoe_filter_blue: i32,
    umamoe_filter_white: String,
    borrow_search_sc_id: i32,
    borrow_holders: Vec<SupportHolderRow>,
    borrow_status: String,
    borrow_searching: bool,
    slot_searching: bool,

    friend_filter: String,
    friend_search: String,
    acc_search: String,

    dump_verbose: bool,
    dump_meta_path: String,
    dump_status_cache: Option<(DumpStatusDto, Instant)>,

    cfg_apikey: String,
    cfg_master: String,
    cfg_umadump_dir: String,
    cfg_umadump_exe: String,
    cfg_allow_apt: bool,
    cfg_diversity: bool,
    cfg_scenario_mode: String,
    key_test_msg: String,
    key_test_ok: Option<bool>,
    cfg_save_msg: String,

    batch_running: bool,
    batch_done: usize,
    batch_total: usize,
    batch_msg: String,
    batch_started_at: Option<Instant>,

    enrich_running: bool,
    enrich_done: usize,
    enrich_total: usize,
    enrich_msg: String,
    enrich_started_at: Option<Instant>,

    recalc_running: bool,
    recalc_run_id: u64,
    recalc_cancel: Option<Arc<AtomicBool>>,
    recalc_frac: f32,
    recalc_stage: String,
    recalc_detail: String,
    recalc_started_at: Option<Instant>,

    show_setup_wizard: bool,
    setup_show_key: bool,
    setup_status_msg: String,
    setup_status_ok: Option<bool>,

    show_export_log_modal: bool,
    export_score_low: String,
    export_score_avg: String,
    export_score_high: String,
    export_difficulty: String,
    export_parfait: String,
    export_tt_class: i32,
    export_notes: String,
    export_last_saved_path: Option<PathBuf>,
    export_status_msg: String,
    export_status_ok: Option<bool>,

    toast: Option<(String, Instant)>,
    ctx: egui::Context,
    bg_tx: Sender<BgMsg>,
    bg_rx: Receiver<BgMsg>,
}

impl Drop for UmaBestApp {
    fn drop(&mut self) {
        if let Some(cancel) = &self.recalc_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        let _ = self.core.dumper.stop();
    }
}

impl UmaBestApp {
    pub fn new(app_dir: PathBuf, ctx: egui::Context) -> Self {
        let core = AppCore::load_from_disk_fast(app_dir);
        theme::apply_to_egui(&ctx, theme::current_mode());
        let logo_tex = image::load_from_memory(include_bytes!("../assets/logo.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                ctx.load_texture("app_brand_logo", color_img, egui::TextureOptions::LINEAR)
            });
        let img_cache = ImageCache::new(&core.cache_dir, ctx.clone());
        let (bg_tx, bg_rx) = mpsc::channel();
        let dumper_found = core.dumper.get_status().exe_found;
        let show_wizard = !core.config_existed || (!dumper_found && !core.config.onboarding_completed);

        let mut app = Self {
            cfg_apikey: core.config.uma_moe_api_key.clone(),
            cfg_master: core.config.master_db_path.clone(),
            cfg_umadump_dir: if core.config.umadump_dir.is_empty() {
                core.account.umadump_dir.clone()
            } else {
                core.config.umadump_dir.clone()
            },
            cfg_umadump_exe: if core.config.umadump_exe_path.is_empty() {
                core.dumper.get_status().exe_path
            } else {
                core.config.umadump_exe_path.clone()
            },
            cfg_allow_apt: core.config.allow_aptitude_upgrade,
            cfg_diversity: core.config.prefer_style_diversity,
            cfg_scenario_mode: if core.config.scenario_mode.is_empty() {
                "auto".to_string()
            } else {
                core.config.scenario_mode.clone()
            },
            core,
            img_cache,
            logo_tex,
            active_tab: ActiveTab::Plan,
            acc_subtab: AccountSubTab::Cards,
            modal_slot_key: None,
            modal_subtab: ModalSubTab::Deck,
            plan_compact_mode: false,
            show_top3_upgrades: true,
            rental_expanded: false,
            selected_skill_id: None,
            selected_skill_anchor: None,
            skill_popup_height: 260.0,
            modal_vet_key: None,
            vet_selected_skill_id: None,
            vet_selected_skill_anchor: None,
            show_lb_spikes_popup: false,
            lb_popup_anchor: None,
            lb_popup_height: 260.0,
            whatif_style: None,
            whatif_swaps: HashMap::new(),
            whatif_cache: None,
            whatif_picker_slot: None,
            whatif_picker_search: String::new(),
            umamoe_filter_blue: 0,
            umamoe_filter_white: String::new(),
            borrow_search_sc_id: 0,
            borrow_holders: Vec::new(),
            borrow_status: String::new(),
            borrow_searching: false,
            slot_searching: false,
            friend_filter: "all".to_string(),
            friend_search: String::new(),
            acc_search: String::new(),
            dump_verbose: false,
            dump_meta_path: String::new(),
            dump_status_cache: None,
            key_test_msg: String::new(),
            key_test_ok: None,
            cfg_save_msg: String::new(),
            batch_running: false,
            batch_done: 0,
            batch_total: 0,
            batch_msg: String::new(),
            batch_started_at: None,
            enrich_running: false,
            enrich_done: 0,
            enrich_total: 0,
            enrich_msg: String::new(),
            enrich_started_at: None,
            recalc_running: false,
            recalc_run_id: 0,
            recalc_cancel: None,
            recalc_frac: 0.0,
            recalc_stage: String::new(),
            recalc_detail: String::new(),
            recalc_started_at: None,
            show_setup_wizard: show_wizard,
            setup_show_key: false,
            setup_status_msg: String::new(),
            setup_status_ok: None,
            show_export_log_modal: false,
            export_score_low: String::new(),
            export_score_avg: String::new(),
            export_score_high: String::new(),
            export_difficulty: "top".to_string(),
            export_parfait: "no".to_string(),
            export_tt_class: 6,
            export_notes: String::new(),
            export_last_saved_path: None,
            export_status_msg: String::new(),
            export_status_ok: None,
            toast: None,
            ctx: ctx.clone(),
            bg_tx,
            bg_rx,
        };
        app.sync_config_fields();
        app.start_plan_recalc();
        app
    }

    fn open_runner_slot_modal(&mut self, sk: String) {
        self.modal_slot_key = Some(sk);
        self.modal_subtab = ModalSubTab::Deck;
        self.rental_expanded = false;
        self.selected_skill_id = None;
        self.selected_skill_anchor = None;
        self.whatif_style = None;
        self.whatif_swaps.clear();
        self.whatif_cache = None;
        self.whatif_picker_slot = None;
        self.whatif_picker_search.clear();
        self.umamoe_filter_blue = 0;
        self.umamoe_filter_white.clear();
        self.borrow_holders.clear();
        self.borrow_status.clear();
    }

    fn start_plan_recalc(&mut self) {
        if let Some(prev) = &self.recalc_cancel {
            prev.store(true, Ordering::Relaxed);
        }
        self.recalc_run_id = self.recalc_run_id.wrapping_add(1);
        let run_id = self.recalc_run_id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.recalc_cancel = Some(Arc::clone(&cancel));
        self.recalc_running = true;
        self.recalc_frac = 0.0;
        self.recalc_stage = i18n::t("opt.prog.calculating");
        self.recalc_detail.clear();
        self.recalc_started_at = Some(Instant::now());

        let master = Arc::clone(&self.core.master);
        let account = self.core.account.clone();
        let config = self.core.config.clone();
        let cache = self.core.slot_rental_cache.clone();
        let tx = self.bg_tx.clone();
        let ctx_bg = self.ctx.clone();

        thread::spawn(move || {
            if let Some(plan) = build_optimal_plan_with_progress(
                &master,
                &account,
                &config,
                &cache,
                &cancel,
                |prog| {
                    let _ = tx.send(BgMsg::RecalcProgress { run_id, prog });
                    ctx_bg.request_repaint();
                },
            ) {
                let _ = tx.send(BgMsg::RecalcFinished { run_id, plan });
                ctx_bg.request_repaint();
            }
        });
    }

    fn reload_data_async(&mut self, reload_master: bool) {
        self.core.reload_data_only(reload_master);
        self.start_plan_recalc();
    }

    fn install_umadump_exe(&mut self, src_path: &Path) -> Result<String, String> {
        if !src_path.is_file() {
            return Err(i18n::t("install.err_not_file"));
        }
        let is_exe = src_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if !is_exe {
            return Err(i18n::t("install.err_not_exe"));
        }

        let already_installed = self.current_dump_status().exe_found;
        let src_dir = src_path.parent();
        let src_has_umadump_context = src_dir.is_some_and(|dir| {
            let folder_matches = dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().starts_with("umadump"));
            let has_dump_files = [
                "config.json",
                "card_data.json",
                "support_card_data.json",
                "trained_chara_data.json",
                "friend_data.json",
            ]
            .iter()
            .any(|f| dir.join(f).is_file());
            folder_matches || has_dump_files
        });

        let (final_exe, final_dir, toast_key) = if already_installed || src_has_umadump_context {
            let exe = src_path.to_path_buf();
            let dir = src_dir
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| self.core.app_dir.join("umadump"));
            (exe, dir, "install.ok_linked")
        } else {
            let target_dir = self.core.app_dir.join("umadump");
            let td_str = target_dir.display().to_string();
            fs::create_dir_all(&target_dir).map_err(|e| i18n::tf("install.err_mkdir", &[&td_str, &e.to_string()]))?;
            let dst_path = target_dir.join("umadump.exe");
            let same_file = match (fs::canonicalize(src_path), fs::canonicalize(&dst_path)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
            if !same_file {
                fs::copy(src_path, &dst_path).map_err(|e| i18n::tf("install.err_copy", &[&e.to_string()]))?;
            }
            (dst_path, target_dir, "install.ok")
        };

        let dst_str = final_exe.to_string_lossy().into_owned();
        let dir_str = final_dir.to_string_lossy().into_owned();
        self.core.config.umadump_exe_path = dst_str.clone();
        self.core.config.umadump_dir = dir_str.clone();
        self.core.save_config();
        self.core.dumper.update_paths(dst_str.clone(), dir_str);
        self.dump_status_cache = None;
        self.reload_data_async(false);
        self.sync_config_fields();

        Ok(i18n::tf(toast_key, &[&dst_str]))
    }

    fn switch_language(&mut self, ctx: &egui::Context, code: &str) {
        if i18n::set_locale(code) {
            let meta = i18n::current_meta();
            self.core.config.language = meta.code.clone();
            self.core.save_config();
            self.borrow_status.clear();
            self.key_test_msg.clear();
            self.cfg_save_msg.clear();
            self.setup_status_msg.clear();
            self.start_plan_recalc();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(i18n::t("app.window_title")));
            self.show_toast(i18n::tf("toast.lang_changed", &[&meta.name]));
        }
    }

    fn switch_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        theme::set_mode(mode);
        theme::apply_to_egui(ctx, mode);
        self.core.config.theme = mode.as_str().to_string();
        self.core.save_config();
        let label = i18n::t(if mode == ThemeMode::Light {
            "theme.light"
        } else {
            "theme.dark"
        });
        self.show_toast(i18n::tf("toast.theme_changed", &[&label]));
    }

    fn start_key_test(&mut self, raw_key: &str) {
        self.key_test_ok = None;
        self.key_test_msg = i18n::t("settings.testing");
        let umamoe = Arc::clone(&self.core.umamoe);
        let key = raw_key.trim().to_string();
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let (ok, msg) = umamoe.test_api_key(&key);
            let _ = tx.send(BgMsg::KeyTested { ok, msg });
        });
    }

    fn sync_config_fields(&mut self) {
        self.cfg_apikey = self.core.config.uma_moe_api_key.clone();
        self.cfg_master = self.core.config.master_db_path.clone();
        self.cfg_umadump_dir = if self.core.config.umadump_dir.is_empty() {
            self.core.account.umadump_dir.clone()
        } else {
            self.core.config.umadump_dir.clone()
        };
        self.cfg_umadump_exe = if self.core.config.umadump_exe_path.is_empty() {
            self.core.dumper.get_status().exe_path
        } else {
            self.core.config.umadump_exe_path.clone()
        };
        self.cfg_allow_apt = self.core.config.allow_aptitude_upgrade;
        self.cfg_diversity = self.core.config.prefer_style_diversity;
        self.cfg_scenario_mode = if self.core.config.scenario_mode.is_empty() {
            "auto".to_string()
        } else {
            self.core.config.scenario_mode.clone()
        };
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn copy_with_toast(&mut self, ctx: &egui::Context, text: &str, label: &str) {
        ctx.copy_text(text.to_string());
        self.show_toast(i18n::tf("toast.copied", &[label, text]));
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        if self.img_cache.poll(ctx) {
            ctx.request_repaint();
        }
        if self.core.dumper.take_reload_pending() {
            self.reload_data_async(false);
            self.show_toast(i18n::t("toast.dump_updated"));
        }
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgMsg::KeyTested { ok, msg } => {
                    self.key_test_ok = Some(ok);
                    self.key_test_msg = msg;
                }
                BgMsg::SlotSearched { slot_key, cands, msg } => {
                    self.slot_searching = false;
                    if !cands.is_empty() {
                        self.core.slot_rental_cache.insert(slot_key, cands);
                        self.core.umamoe.save_slot_cache(&self.core.slot_rental_cache);
                        self.start_plan_recalc();
                    }
                    self.show_toast(msg);
                }
                BgMsg::SupportSearched { sc_id, holders, msg } => {
                    self.borrow_searching = false;
                    self.borrow_search_sc_id = sc_id;
                    self.borrow_holders = holders;
                    self.borrow_status = msg;
                }
                BgMsg::BatchProgress { done, total, msg } => {
                    self.batch_running = true;
                    self.batch_done = done;
                    self.batch_total = total;
                    self.batch_msg = msg;
                }
                BgMsg::BatchFinished { updates, msg } => {
                    self.batch_running = false;
                    self.batch_started_at = None;
                    for (sk, cands) in updates {
                        if !cands.is_empty() {
                            self.core.slot_rental_cache.insert(sk, cands);
                        }
                    }
                    self.core.umamoe.save_slot_cache(&self.core.slot_rental_cache);
                    self.start_plan_recalc();
                    self.show_toast(msg);
                }
                BgMsg::EnrichProgress { done, total, msg } => {
                    self.enrich_running = true;
                    self.enrich_done = done;
                    self.enrich_total = total;
                    self.enrich_msg = msg;
                }
                BgMsg::EnrichFinished { updates, msg } => {
                    self.enrich_running = false;
                    self.enrich_started_at = None;
                    for (vid, cand) in updates {
                        self.core.friend_enrichment_cache.insert(vid, cand);
                    }
                    self.core.umamoe.save_friend_enrichment_cache(&self.core.friend_enrichment_cache);
                    apply_friend_enrichments(&mut self.core.account, &self.core.friend_enrichment_cache);
                    self.start_plan_recalc();
                    self.show_toast(msg);
                }
                BgMsg::RecalcProgress { run_id, prog } => {
                    if run_id == self.recalc_run_id {
                        self.recalc_running = true;
                        self.recalc_frac = prog.fraction.clamp(0.0, 1.0);
                        self.recalc_stage = prog.stage;
                        self.recalc_detail = prog.detail;
                    }
                }
                BgMsg::RecalcFinished { run_id, plan } => {
                    if run_id == self.recalc_run_id {
                        self.recalc_running = false;
                        self.recalc_frac = 1.0;
                        self.recalc_started_at = None;
                        self.recalc_cancel = None;
                        self.core.plan = plan;
                        self.whatif_cache = None;
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    fn start_batch_search(&mut self) {
        if self.batch_running {
            return;
        }
        if self.core.config.uma_moe_api_key.trim().is_empty() {
            self.show_toast(i18n::t("toast.need_api_key"));
            return;
        }
        let mut slots: Vec<RunnerPlan> = Vec::new();
        for cp in &self.core.plan.categories {
            for r in &cp.runners {
                slots.push(r.clone());
            }
        }
        if slots.is_empty() {
            return;
        }
        self.batch_running = true;
        self.batch_done = 0;
        self.batch_total = slots.len();
        self.batch_msg = i18n::t("bg.batch_start");
        self.batch_started_at = Some(Instant::now());

        let umamoe = Arc::clone(&self.core.umamoe);
        let master = Arc::clone(&self.core.master);
        let api_key = self.core.config.uma_moe_api_key.clone();
        let friend_ids: HashSet<i64> = self.core.account.friend_viewer_ids.iter().copied().collect();
        let tx = self.bg_tx.clone();

        thread::spawn(move || {
            let total = slots.len();
            let mut updates = Vec::new();
            for (i, rp) in slots.iter().enumerate() {
                let _ = tx.send(BgMsg::BatchProgress {
                    done: i,
                    total,
                    msg: i18n::tf(
                        "bg.batch_progress",
                        &[&(i + 1).to_string(), &total.to_string(), &rp.name, &rp.category_name],
                    ),
                });
                let (cands, _) = umamoe.search_rental_parents_for_runner(&master, rp, &api_key, &friend_ids);
                if !cands.is_empty() {
                    updates.push((rp.slot_key.clone(), cands));
                }
            }
            let tot_s = total.to_string();
            let _ = tx.send(BgMsg::BatchFinished {
                updates,
                msg: i18n::tf("bg.batch_done", &[&tot_s, &tot_s]),
            });
        });
    }

    fn start_friend_enrichment(&mut self) {
        if self.enrich_running {
            return;
        }
        if self.core.config.uma_moe_api_key.trim().is_empty() {
            self.show_toast(i18n::t("toast.need_api_key"));
            return;
        }
        let friends_to_check: Vec<(i64, String)> = self
            .core
            .account
            .following_friends
            .iter()
            .filter(|f| !self.core.friend_enrichment_cache.contains_key(&f.viewer_id))
            .map(|f| (f.viewer_id, f.name.clone()))
            .collect();
        if friends_to_check.is_empty() {
            self.show_toast(i18n::t("toast.friends_all_checked"));
            return;
        }
        self.enrich_running = true;
        self.enrich_done = 0;
        self.enrich_total = friends_to_check.len();
        self.enrich_msg = i18n::t("bg.enrich_start");
        self.enrich_started_at = Some(Instant::now());

        let umamoe = Arc::clone(&self.core.umamoe);
        let master = Arc::clone(&self.core.master);
        let api_key = self.core.config.uma_moe_api_key.clone();
        let tx = self.bg_tx.clone();

        thread::spawn(move || {
            let total = friends_to_check.len();
            let mut updates = HashMap::new();
            let mut enriched = 0;
            for (i, (vid, name)) in friends_to_check.iter().enumerate() {
                let _ = tx.send(BgMsg::EnrichProgress {
                    done: i,
                    total,
                    msg: i18n::tf("bg.enrich_progress", &[&(i + 1).to_string(), &total.to_string(), name]),
                });
                if let Some(cand) = umamoe.lookup_trainer_inheritance(&master, *vid, &api_key) {
                    updates.insert(*vid, cand);
                    enriched += 1;
                }
            }
            let _ = tx.send(BgMsg::EnrichFinished {
                updates,
                msg: i18n::tf("bg.enrich_done", &[&enriched.to_string(), &total.to_string()]),
            });
        });
    }

    fn trigger_dump(&mut self, mode: &str) {
        self.dump_status_cache = None;
        match self.core.dumper.start(mode, self.dump_verbose, &self.dump_meta_path) {
            Ok(msg) => self.show_toast(msg),
            Err(e) => self.show_toast(e),
        }
    }

    fn current_dump_status(&mut self) -> DumpStatusDto {
        let stale = match &self.dump_status_cache {
            Some((_, at)) => at.elapsed() >= Duration::from_millis(350),
            None => true,
        };
        if stale {
            let st = self.core.dumper.get_status();
            self.dump_status_cache = Some((st.clone(), Instant::now()));
            st
        } else {
            self.dump_status_cache.as_ref().unwrap().0.clone()
        }
    }
}

impl eframe::App for UmaBestApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);
        let p = theme::palette();

        let dump_running = self.core.dumper.is_running();
        if dump_running || self.batch_running || self.enrich_running || self.slot_searching || self.borrow_searching {
            ctx.request_repaint_after(Duration::from_millis(200));
        }

        let mut lb_toggle_clicked = false;

        // Top Header + Status + Navigation
        egui::TopBottomPanel::top("topbar")
            .frame(
                egui::Frame::new()
                    .fill(p.topbar_bg)
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0_f32, p.border)),
            )
            .show(ctx, |ui| {
                // Row 1: Brand + Compact Utility Toggles (Language, Theme)
                let hdr_sum = i18n::tf(
                    "app.header_summary",
                    &[
                        &self.core.account.owned_cards.len().to_string(),
                        &self.core.account.owned_supports.len().to_string(),
                        &self.core.account.veterans.len().to_string(),
                        &self.core.account.following_friends.len().to_string(),
                        &self.core.account.last_dump_time,
                    ],
                );
                let mut hdr_lang: Option<String> = None;
                let mut hdr_theme: Option<ThemeMode> = None;
                let mut lb_btn_rect: Option<egui::Rect> = None;
                let spike_cnt = self.core.plan.support_lb_spikes.len();
                row_split_right(
                    ui,
                    40.0,
                    |ui| {
                        if let Some(code) = render_lang_selector(ui, "top_lang_btn") {
                            hdr_lang = Some(code);
                        }
                        if let Some(mode) = render_theme_toggle_btn(ui) {
                            hdr_theme = Some(mode);
                        }
                        if spike_cnt > 0 {
                            let lbl = i18n::tf("lb_spike.btn", &[&spike_cnt.to_string()]);
                            let (bg, brd, fg) = if self.show_lb_spikes_popup {
                                (p.accent_green, p.accent_green_hover, p.accent_green_btn_fg)
                            } else {
                                (p.btn_sec_bg, p.btn_sec_border, p.accent_green_text)
                            };
                            let resp = ui
                                .add(
                                    egui::Button::new(RichText::new(lbl).strong().size(11.5).color(fg))
                                        .fill(bg)
                                        .stroke(Stroke::new(1.0_f32, brd))
                                        .corner_radius(CornerRadius::same(7))
                                        .min_size(Vec2::new(0.0, 28.0)),
                                )
                                .on_hover_text(i18n::t("lb_spike.tooltip"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            lb_btn_rect = Some(resp.rect);
                            if resp.clicked() {
                                lb_toggle_clicked = true;
                            }
                        }
                    },
                    |ui| {
                        if let Some(tex) = &self.logo_tex {
                            ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(40.0, 40.0)));
                        } else {
                            egui::Frame::new()
                                .fill(p.accent_green)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.label(RichText::new("UB").strong().size(15.0).color(p.accent_green_btn_fg));
                                });
                        }
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("UmaBest").strong().size(17.0).color(p.text_primary));
                                ui.label(RichText::new(i18n::t("app.brand_subtitle")).strong().size(12.0).color(p.accent_green_text));
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&hdr_sum)
                                        .size(11.5)
                                        .color(p.text_muted),
                                )
                                .truncate(),
                            );
                        });
                    },
                );
                if let Some(code) = hdr_lang {
                    self.switch_language(ctx, &code);
                }
                if let Some(mode) = hdr_theme {
                    self.switch_theme(ctx, mode);
                }
                if let Some(r) = lb_btn_rect {
                    self.lb_popup_anchor = Some(r);
                }
                if lb_toggle_clicked {
                    self.show_lb_spikes_popup = !self.show_lb_spikes_popup;
                }

                ui.add_space(6.0);

                // Row 2: Status Pills
                ui.horizontal_wrapped(|ui| {
                    status_pill(
                        ui,
                        &if self.core.master.is_loaded {
                            i18n::t("app.status.master_ok")
                        } else {
                            i18n::t("app.status.master_missing")
                        },
                        self.core.master.is_loaded,
                    );
                    status_pill(
                        ui,
                        &if self.core.account.is_loaded {
                            i18n::tf(
                                "app.status.umadump_ok",
                                &[
                                    &self.core.account.owned_cards.len().to_string(),
                                    &self.core.account.owned_supports.len().to_string(),
                                    &self.core.account.veterans.len().to_string(),
                                ],
                            )
                        } else {
                            i18n::t("app.status.umadump_empty")
                        },
                        self.core.account.is_loaded,
                    );
                    let has_key = !self.core.config.uma_moe_api_key.trim().is_empty();
                    status_pill(
                        ui,
                        &if has_key {
                            i18n::t("app.status.umamoe_ok")
                        } else {
                            i18n::t("app.status.umamoe_missing")
                        },
                        has_key,
                    );
                    if dump_running {
                        status_pill(ui, &i18n::t("app.status.umadump_running"), true);
                    }
                });

                if self.recalc_running {
                    ui.add_space(6.0);
                    let pct = (self.recalc_frac * 100.0).round() as i32;
                    let left = if self.recalc_detail.is_empty() {
                        self.recalc_stage.clone()
                    } else {
                        format!("{} — {}", self.recalc_stage, self.recalc_detail)
                    };
                    let mut right = format!("{}%", pct);
                    if let Some(eta) = format_eta(self.recalc_started_at, self.recalc_frac) {
                        right = format!("{}% · {}", pct, eta);
                    }
                    render_progress_bar(ui, self.recalc_frac, &left, &right, p.progress_fill_alt);
                }

                if self.batch_running {
                    ui.add_space(6.0);
                    let frac = if self.batch_total > 0 {
                        (self.batch_done as f32) / (self.batch_total as f32)
                    } else {
                        0.0
                    };
                    let pct = (frac * 100.0).round() as i32;
                    let mut right = format!("{}/{} ({}%)", self.batch_done, self.batch_total, pct);
                    if let Some(eta) = format_eta(self.batch_started_at, frac) {
                        right.push_str(&format!(" · {}", eta));
                    }
                    render_progress_bar(ui, frac, &self.batch_msg, &right, p.progress_fill);
                }

                ui.add_space(6.0);

                // Row 3: Navigation Tabs (Left) + Primary Actions (Right)
                let mut hdr_recalc = false;
                let mut hdr_batch = false;
                let mut hdr_dump = false;
                let batch_running = self.batch_running;
                let recalc_running = self.recalc_running;
                let recalc_btn_label = if recalc_running {
                    i18n::t("app.btn.recalculating")
                } else {
                    i18n::t("app.btn.recalculate")
                };
                let tabs_list = [
                    (ActiveTab::Plan, "tab.plan"),
                    (ActiveTab::Current, "tab.current"),
                    (ActiveTab::Friends, "tab.friends"),
                    (ActiveTab::Account, "tab.account"),
                    (ActiveTab::Dump, "tab.dump"),
                    (ActiveTab::Settings, "tab.settings"),
                ];

                if ui.available_width() >= 1180.0 {
                    row_split_right(
                        ui,
                        36.0,
                        |ui| {
                            if btn_secondary_lg_enabled(ui, !recalc_running, &recalc_btn_label).clicked() {
                                hdr_recalc = true;
                            }
                            if btn_accent2_lg(ui, !batch_running, &i18n::t("app.btn.find_all_legacies")).clicked() {
                                hdr_batch = true;
                            }
                            if btn_primary_lg(ui, &i18n::t("app.btn.dump")).clicked() {
                                hdr_dump = true;
                            }
                        },
                        |ui| {
                            for (tab, label_key) in tabs_list {
                                let selected = self.active_tab == tab;
                                if tab_pill_btn(ui, &i18n::t(label_key), selected).clicked() {
                                    self.active_tab = tab;
                                    if tab == ActiveTab::Dump {
                                        self.dump_status_cache = None;
                                    }
                                }
                            }
                        },
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for (tab, label_key) in tabs_list {
                            let selected = self.active_tab == tab;
                            if tab_pill_btn(ui, &i18n::t(label_key), selected).clicked() {
                                self.active_tab = tab;
                                if tab == ActiveTab::Dump {
                                    self.dump_status_cache = None;
                                }
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if btn_secondary_lg_enabled(ui, !recalc_running, &recalc_btn_label).clicked() {
                            hdr_recalc = true;
                        }
                        if btn_accent2_lg(ui, !batch_running, &i18n::t("app.btn.find_all_legacies")).clicked() {
                            hdr_batch = true;
                        }
                        if btn_primary_lg(ui, &i18n::t("app.btn.dump")).clicked() {
                            hdr_dump = true;
                        }
                    });
                }
                if hdr_recalc {
                    self.reload_data_async(false);
                    self.show_toast(i18n::t("toast.recalculated"));
                }
                if hdr_batch {
                    self.start_batch_search();
                }
                if hdr_dump {
                    self.active_tab = ActiveTab::Dump;
                    self.trigger_dump("once");
                }
            });

        // Main Content
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.panel_bg).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.active_tab {
                    ActiveTab::Plan => self.render_plan_tab(ui, ctx),
                    ActiveTab::Current => self.render_current_tab(ui, ctx),
                    ActiveTab::Friends => self.render_friends_tab(ui, ctx),
                    ActiveTab::Account => self.render_account_tab(ui),
                    ActiveTab::Dump => {
                        let ds = self.current_dump_status();
                        self.render_dump_tab(ui, &ds);
                    }
                    ActiveTab::Settings => self.render_settings_tab(ui),
                });
            });

        // Runner Build Modal
        if let Some(slot_key) = self.modal_slot_key.clone() {
            if !self.show_setup_wizard {
                self.render_runner_modal(ctx, &slot_key);
            }
        }

        // Veteran Audit Modal
        if let Some((cat_idx, slot_idx)) = self.modal_vet_key {
            if !self.show_setup_wizard && self.modal_slot_key.is_none() {
                self.render_veteran_modal(ctx, cat_idx, slot_idx);
            }
        }

        // Support +1 LB Spike Popover (Top-Right, left of Theme/Language)
        if self.show_lb_spikes_popup && !self.core.plan.support_lb_spikes.is_empty() {
            self.render_lb_spikes_popover(ctx, lb_toggle_clicked);
        }

        // First-Run Setup Wizard Modal
        if self.show_setup_wizard {
            self.render_setup_wizard(ctx);
        }

        // Calibration Log Export Modal
        if self.show_export_log_modal && !self.show_setup_wizard {
            self.render_export_log_modal(ctx);
        }

        // Handle dropped umadump.exe on Dump tab when wizard is closed
        if !self.show_setup_wizard && self.active_tab == ActiveTab::Dump {
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            if let Some(path) = dropped.into_iter().find_map(|d| d.path) {
                match self.install_umadump_exe(&path) {
                    Ok(msg) => self.show_toast(msg),
                    Err(err) => self.show_toast(err),
                }
            }
        }

        // Toast overlay
        if let Some((msg, until)) = &self.toast {
            if Instant::now() < *until {
                egui::Area::new(egui::Id::new("toast_area"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -18.0))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.card_bg)
                            .stroke(Stroke::new(1.2_f32, p.accent_green))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.label(RichText::new(msg).strong().color(p.text_primary));
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                self.toast = None;
            }
        }
    }
}

impl UmaBestApp {
    fn render_plan_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::palette();
        let mut open_slot: Option<String> = None;
        let mut pin_action: Option<(String, i32, bool)> = None;
        let mut exclude_chara: Option<i32> = None;
        let mut reset_overrides = false;

        // Summary strip (uniform 3-column grid + toolbar)
        let gain = self.core.plan.total_expected_tt_score - self.core.plan.current_team_tt_score;
        ui.columns(3, |cols| {
            stat_card_with_tip(
                &mut cols[0],
                &i18n::t("plan.kpi.expected_score"),
                &format!("~{}", fmt_num(self.core.plan.total_expected_tt_score)),
                p.accent_red_text,
                Some(&i18n::tf(
                    "plan.kpi.support_formula",
                    &[
                        &self.core.plan.planned_team_rank,
                        &fmt_num(self.core.plan.planned_team_rating as f64),
                        &fmt_num(self.core.plan.expected_avg_tt_score),
                        &format!("{:.2}", self.core.plan.support_bonus_pct),
                        &format!("{:.1}", self.core.plan.opponent_bonus_pct),
                    ],
                )),
                Some(&i18n::t("plan.kpi.tip_expected")),
            );
            stat_card_with_tip(
                &mut cols[1],
                &i18n::t("plan.kpi.current_team"),
                &format!("~{}", fmt_num(self.core.plan.current_team_tt_score)),
                p.text_primary,
                Some(&i18n::tf(
                    "plan.kpi.base_score",
                    &[
                        &self.core.plan.current_team_rank,
                        &fmt_num(self.core.plan.current_team_rating as f64),
                        &fmt_num(self.core.plan.current_avg_tt_score),
                        &format!("{:.2}", self.core.plan.support_bonus_pct),
                        &format!("{:.1}", self.core.plan.current_opponent_bonus_pct),
                    ],
                )),
                Some(&i18n::t("plan.kpi.tip_current")),
            );
            stat_card_with_tip(
                &mut cols[2],
                &i18n::t("plan.kpi.gain_potential"),
                &format!("{}{}", if gain >= 0.0 { "+" } else { "" }, fmt_num(gain)),
                p.accent_green_text,
                Some(&if self.core.account.is_loaded {
                    i18n::t("plan.kpi.gain_vs_veterans")
                } else {
                    i18n::t("plan.kpi.gain_need_dump")
                }),
                Some(&i18n::t("plan.kpi.tip_gain")),
            );
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if btn_secondary(ui, &i18n::t("plan.btn.setup_wizard")).clicked() {
                self.show_setup_wizard = true;
            }
            if btn_secondary(ui, &i18n::t("plan.btn.reset_pins")).clicked() {
                reset_overrides = true;
            }
            if btn_secondary(ui, &i18n::t("export_log.btn"))
                .on_hover_text(i18n::t("export_log.btn_tip"))
                .clicked()
            {
                self.export_status_msg.clear();
                self.export_status_ok = None;
                self.show_export_log_modal = true;
            }
            ui.add_space(10.0);
            if tab_pill_btn(ui, &i18n::t("plan.view.detailed"), !self.plan_compact_mode).clicked() {
                self.plan_compact_mode = false;
            }
            if tab_pill_btn(ui, &i18n::t("plan.view.compact"), self.plan_compact_mode).clicked() {
                self.plan_compact_mode = true;
            }
        });

        let top3: Vec<UpgradePriorityItem> = self
            .core
            .plan
            .upgrade_priorities
            .iter()
            .filter(|u| u.gain > 0.0)
            .take(3)
            .cloned()
            .collect();
        if self.core.account.is_loaded && !top3.is_empty() {
            ui.add_space(6.0);
            card_box(ui, |ui| {
                row_split_right(
                    ui,
                    22.0,
                    |ui| {
                        let tgl = if self.show_top3_upgrades {
                            i18n::t("plan.top3.hide")
                        } else {
                            i18n::t("plan.top3.show")
                        };
                        if btn_secondary(ui, &tgl).clicked() {
                            self.show_top3_upgrades = !self.show_top3_upgrades;
                        }
                    },
                    |ui| {
                        ui.label(RichText::new(i18n::t("plan.top3.title")).strong().size(13.0).color(p.accent_green_text));
                    },
                );
                if self.show_top3_upgrades {
                    ui.add_space(4.0);
                    ui.columns(top3.len().max(1), |cols| {
                        for (i, u) in top3.iter().enumerate() {
                            let c_ui = &mut cols[i];
                            let resp = egui::Frame::new()
                                .fill(p.subcard_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(c_ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(format!("#{} {}", u.priority_rank, u.category_name)).strong().size(11.5).color(p.text_muted));
                                        ui.label(RichText::new(&u.planned_name).strong().size(12.0));
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(&u.current_name).size(11.0).color(p.text_muted));
                                        ui.label(
                                            RichText::new(format!("+{}", fmt_num(u.gain)))
                                                .strong()
                                                .size(11.5)
                                                .color(p.accent_green_text),
                                        );
                                    });
                                })
                                .response;
                            let click = c_ui
                                .interact(resp.rect, c_ui.make_persistent_id(format!("top3_{}", u.slot_key)), egui::Sense::click())
                                .on_hover_text(i18n::t("plan.runner.btn_build"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if click.clicked() {
                                open_slot = Some(u.slot_key.clone());
                            }
                        }
                    });
                }
            });
        }

        for w in &self.core.plan.warnings {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(p.accent_red_soft_bg)
                .stroke(Stroke::new(1.0_f32, p.accent_red))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(w).color(p.accent_red_text)).wrap());
                });
        }

        if !self.core.account.is_loaded {
            ui.add_space(12.0);
            let ds = self.current_dump_status();
            card_box(ui, |ui| {
                ui.label(RichText::new(i18n::t("plan.welcome.title")).strong().size(18.0).color(p.text_primary));
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t("plan.welcome.desc"))
                            .size(13.0)
                            .color(p.text_secondary),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                let step1_state = if ds.exe_found {
                    i18n::t("plan.welcome.dumper_ok")
                } else {
                    i18n::t("plan.welcome.dumper_missing")
                };
                ui.label(
                    RichText::new(i18n::tf("plan.welcome.step1", &[&step1_state]))
                        .size(12.5)
                        .color(if ds.exe_found { p.accent_green_text } else { p.accent_red_text }),
                );
                ui.label(
                    RichText::new(i18n::t("plan.welcome.step2"))
                        .size(12.5)
                        .color(p.text_secondary),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if btn_primary(ui, &i18n::t("plan.welcome.open_wizard")).clicked() {
                        self.show_setup_wizard = true;
                    }
                    if btn_amber_enabled(ui, ds.exe_found && !ds.is_running, &i18n::t("plan.welcome.run_dump_now")).clicked() {
                        self.active_tab = ActiveTab::Dump;
                        self.trigger_dump("once");
                    }
                });
            });
        }

        ui.add_space(12.0);
        for cat in &self.core.plan.categories {
            card_box(ui, |ui| {
                row_split_right(
                    ui,
                    24.0,
                    |ui| {
                        ui.label(
                            RichText::new(i18n::tf("plan.cat_sum", &[&fmt_num(cat.total_category_score)]))
                                .strong()
                                .color(p.accent_red_text),
                        );
                    },
                    |ui| {
                        ui.label(RichText::new(&cat.category_name_ru).strong().size(16.0).color(p.text_primary));
                    },
                );
                ui.separator();
                ui.columns(cat.runners.len().max(1), |cols| {
                    for (idx, run) in cat.runners.iter().enumerate() {
                        let ui = &mut cols[idx];
                        let border_col = if run.is_ace { p.accent_red } else { p.border };
                        let readiness = slot_readiness_in(&self.core.plan.current_team, run);

                        if self.plan_compact_mode {
                            let resp = egui::Frame::new()
                                .fill(p.subcard_bg)
                                .stroke(Stroke::new(1.0_f32, border_col))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    let card_w = ui.available_width();
                                    let text_w = (card_w - 36.0 - 8.0).max(90.0);
                                    ui.horizontal_top(|ui| {
                                        if let Some(tex) = self.img_cache.get(ImageKey::Chara(run.chara_id, run.card_id), ctx) {
                                            ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(34.0, 40.0)));
                                        } else {
                                            placeholder_box(ui, Vec2::new(34.0, 40.0));
                                        }
                                        ui.allocate_ui_with_layout(Vec2::new(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                            ui.add(egui::Label::new(RichText::new(&run.name).strong().size(12.5).color(p.text_primary)).truncate());
                                            ui.horizontal_wrapped(|ui| {
                                                if run.is_ace {
                                                    color_pill(ui, "ACE", p.accent_red_pill_bg, p.accent_red_text);
                                                }
                                                render_style_pill(ui, run.style_id, &run.style_name);
                                                render_scenario_badge(ui, run.scenario_id, &run.scenario_short_name);
                                            });
                                        });
                                    });
                                    ui.add_space(3.0);
                                    row_split_right(
                                        ui,
                                        18.0,
                                        |ui| {
                                            ui.label(RichText::new(fmt_num(run.expected_tt_score)).strong().size(12.5).color(p.accent_red_text));
                                        },
                                        |ui| {
                                            if let Some((pct, delta)) = readiness {
                                                let col = if pct >= 92 { p.accent_green_text } else if pct >= 78 { p.text_secondary } else { p.error_text };
                                                let sign = if delta >= 0.0 { "+" } else { "" };
                                                ui.label(
                                                    RichText::new(i18n::tf(
                                                        "plan.readiness.pct",
                                                        &[&pct.to_string(), &format!("{}{}", sign, fmt_num(delta))],
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(col),
                                                );
                                            } else {
                                                ui.label(RichText::new(i18n::t("plan.readiness.missing")).size(11.0).color(p.error_text));
                                            }
                                        },
                                    );
                                })
                                .response;
                            let click = ui
                                .interact(resp.rect, ui.make_persistent_id(format!("compact_slot_{}", run.slot_key)), egui::Sense::click())
                                .on_hover_text(i18n::t("plan.runner.btn_build"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if click.clicked() {
                                open_slot = Some(run.slot_key.clone());
                            }
                            continue;
                        }

                        egui::Frame::new()
                            .fill(p.subcard_bg)
                            .stroke(Stroke::new(1.0_f32, border_col))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                let card_w = ui.available_width();
                                let text_w = (card_w - 44.0 - 8.0).max(120.0);
                                ui.horizontal_top(|ui| {
                                    ui.allocate_ui_with_layout(Vec2::new(44.0, 52.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                                        if let Some(tex) = self.img_cache.get(ImageKey::Chara(run.chara_id, run.card_id), ctx) {
                                            let img = egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(42.0, 50.0));
                                            ui.add(img);
                                        } else {
                                            placeholder_box(ui, Vec2::new(42.0, 50.0));
                                        }
                                    });
                                    ui.allocate_ui_with_layout(Vec2::new(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.add(egui::Label::new(RichText::new(&run.name).strong().size(13.5).color(p.text_primary)).wrap());
                                        ui.horizontal_wrapped(|ui| {
                                            if run.is_ace {
                                                color_pill(ui, &i18n::t("plan.runner.ace"), p.accent_red_pill_bg, p.accent_red_text);
                                            }
                                            render_scenario_badge(ui, run.scenario_id, &run.scenario_short_name);
                                            render_style_pill(ui, run.style_id, &run.style_name);
                                            if run.is_pinned {
                                                color_pill(ui, "PIN", p.accent_green_pill_bg, p.accent_green_text);
                                            }
                                        });
                                    });
                                });
                                if self.core.account.is_loaded {
                                    ui.add_space(3.0);
                                    if let Some((pct, delta)) = readiness {
                                        let col = if pct >= 92 { p.accent_green_text } else if pct >= 78 { p.text_secondary } else { p.error_text };
                                        let sign = if delta >= 0.0 { "+" } else { "" };
                                        ui.label(
                                            RichText::new(i18n::tf(
                                                "plan.readiness.pct",
                                                &[&pct.to_string(), &format!("{}{}", sign, fmt_num(delta))],
                                            ))
                                            .size(11.0)
                                            .color(col),
                                        );
                                    } else {
                                        ui.label(RichText::new(i18n::t("plan.readiness.missing")).size(11.0).color(p.error_text));
                                    }
                                }
                                ui.add_space(4.0);
                                row_split_right(
                                    ui,
                                    20.0,
                                    |ui| {
                                        ui.label(
                                            RichText::new(fmt_num(run.expected_tt_score))
                                                .strong()
                                                .size(13.5)
                                                .color(p.accent_red_text),
                                        );
                                    },
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(i18n::tf(
                                                    "plan.runner.apt_line",
                                                    &[
                                                        &run.surface_apt,
                                                        &run.distance_apt,
                                                        &run.style_apt,
                                                        &run.rarity.to_string(),
                                                        &run.talent_level.to_string(),
                                                    ],
                                                ))
                                                .size(11.5)
                                                .color(p.text_muted),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::tf("plan.runner.deck_line", &[&run.deck.deck_pattern])).size(12.0),
                                    )
                                    .wrap(),
                                );
                                let borrow_str = run
                                    .deck
                                    .borrow_card
                                    .as_ref()
                                    .map(|b| b.name.as_str())
                                    .unwrap_or("—");
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("Borrow: {}", borrow_str)).size(11.5).color(p.text_secondary));
                                    if run.deck.borrow_card.as_ref().is_some_and(|b| b.borrow_in_friends) {
                                        color_pill(ui, &i18n::t("plan.runner.in_friends"), p.accent_green_pill_bg, p.accent_green_text);
                                    }
                                });

                                let p1_txt = run
                                    .parents
                                    .parent_1
                                    .as_ref()
                                    .map(|par| format!("{} (Aff {})", par.name, par.affinity_to_trainee))
                                    .unwrap_or_else(|| i18n::t("plan.runner.no_veteran"));
                                let p2_txt = if let Some(sel) = &run.parents.selected_rental_parent_2 {
                                    format!(
                                        "{} ({} {}, ID: {}){}",
                                        sel.main_name,
                                        sel.affinity_symbol,
                                        sel.combined_affinity,
                                        sel.account_id,
                                        if sel.is_following_friend {
                                            i18n::t("plan.runner.in_friends_suffix")
                                        } else {
                                            String::new()
                                        }
                                    )
                                } else {
                                    i18n::tf(
                                        "plan.runner.need_blue",
                                        &[
                                            &run.parents.ideal_parent_2.needed_pink_name,
                                            &run.parents.ideal_parent_2.needed_pink_stars.to_string(),
                                        ],
                                    )
                                };
                                ui.add(egui::Label::new(RichText::new(format!("P1: {}", p1_txt)).size(11.5).color(p.text_muted)).wrap());
                                ui.add(egui::Label::new(RichText::new(format!("P2: {}", p2_txt)).size(11.5).color(p.text_muted)).wrap());

                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if btn_primary(ui, &i18n::t("plan.runner.btn_build")).clicked() {
                                        open_slot = Some(run.slot_key.clone());
                                    }
                                    let pin_lbl = if run.is_pinned {
                                        i18n::t("plan.runner.btn_unpin")
                                    } else {
                                        i18n::t("plan.runner.btn_pin")
                                    };
                                    if btn_secondary(ui, &pin_lbl).clicked() {
                                        pin_action = Some((run.slot_key.clone(), run.card_id, run.is_pinned));
                                    }
                                    if btn_danger(ui, "✕").on_hover_text(i18n::t("plan.runner.exclude_tip")).clicked() {
                                        exclude_chara = Some(run.chara_id);
                                    }
                                });
                            });
                    }
                });
            });
            ui.add_space(10.0);
        }

        if reset_overrides {
            self.core.config.pinned_slots.clear();
            self.core.config.excluded_chara_ids.clear();
            self.core.config.selected_local_parent1.clear();
            self.core.config.selected_rental_parent2.clear();
            self.core.config.style_overrides.clear();
            self.core.save_config();
            self.start_plan_recalc();
            self.show_toast(i18n::t("toast.pins_reset"));
        } else if let Some((sk, cid, was_pinned)) = pin_action {
            if was_pinned {
                self.core.config.pinned_slots.remove(&sk);
            } else {
                self.core.config.pinned_slots.insert(sk, cid);
            }
            self.core.save_config();
            self.start_plan_recalc();
        } else if let Some(cid) = exclude_chara {
            if !self.core.config.excluded_chara_ids.contains(&cid) {
                self.core.config.excluded_chara_ids.push(cid);
            }
            self.core.save_config();
            self.start_plan_recalc();
        }

        if let Some(sk) = open_slot {
            self.open_runner_slot_modal(sk);
            ctx.request_repaint();
        }
    }

    fn render_runner_modal(&mut self, ctx: &egui::Context, slot_key: &str) {
        let p = theme::palette();
        let Some(run) = self.find_runner(slot_key).cloned() else {
            self.modal_slot_key = None;
            return;
        };

        let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut close_modal = false;
        if esc_pressed {
            if self.selected_skill_id.is_some() {
                self.selected_skill_id = None;
                self.selected_skill_anchor = None;
            } else {
                close_modal = true;
            }
        }
        let mut p1_change: Option<i64> = None;
        let mut p2_select: Option<String> = None;
        let mut do_search_slot = false;
        let mut do_search_borrow: Option<i32> = None;
        let mut copy_req: Option<(String, &'static str)> = None;
        let mut clicked_skill: Option<(i32, egui::Rect)> = None;

        let mut save_style_override: Option<i32> = None;
        let mut whatif_changed = false;
        let mut reset_whatif = false;

        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 32.0).min(1240.0).max(400.0);
        let modal_h = (screen.height() - 32.0).min(860.0).max(320.0);

        // Dark semi-transparent backdrop behind modal
        egui::Area::new(egui::Id::new("runner_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(rect, CornerRadius::ZERO, p.backdrop);
                if resp.clicked() {
                    close_modal = true;
                }
            });

        egui::Window::new("runner_build_modal")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .max_size(Vec2::new(modal_w, modal_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(p.modal_bg)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                let inner_w = (modal_w - 28.0).max(360.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                // Custom styled modal header bar
                row_split_right(
                    ui,
                    30.0,
                    |ui| {
                        if btn_secondary(ui, &i18n::t("modal.close")).clicked() {
                            close_modal = true;
                        }
                    },
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(&run.name).strong().size(18.0).color(p.text_primary)).truncate());
                        if run.is_ace {
                            color_pill(ui, &i18n::t("plan.runner.ace"), p.accent_red_pill_bg, p.accent_red_text);
                        }
                        render_scenario_badge(ui, run.scenario_id, &run.scenario_short_name);
                        render_style_pill(ui, run.style_id, &run.style_name);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{} · TT {}",
                                    run.category_name,
                                    fmt_num(run.expected_tt_score)
                                ))
                                .size(12.5)
                                .color(p.text_muted),
                            )
                            .truncate(),
                        );
                    },
                );
                ui.separator();

                let content_w = (inner_w - 2.0).max(340.0);
                egui::ScrollArea::vertical()
                    .id_salt("modal_body_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width(inner_w)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(content_w);
                        ui.set_max_width(content_w);

                        // 1. HERO OVERVIEW
                        let left_col_w = 192.0_f32;
                        let right_col_w = (content_w - left_col_w - 10.0).max(200.0);
                        ui.horizontal_top(|ui| {
                            // Left portrait column
                            ui.allocate_ui_with_layout(Vec2::new(left_col_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                egui::Frame::new()
                                    .fill(p.subcard_bg)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width((left_col_w - 24.0).max(120.0));
                                        ui.vertical_centered(|ui| {
                                            if let Some(tex) = self.img_cache.get(ImageKey::Chara(run.chara_id, run.card_id), ctx) {
                                                let img = egui::Image::new((tex.id(), tex.size_vec2()))
                                                    .fit_to_exact_size(Vec2::new(152.0, 182.0));
                                                ui.add(img);
                                            } else {
                                                placeholder_box(ui, Vec2::new(152.0, 182.0));
                                            }
                                            ui.add_space(6.0);
                                            ui.horizontal_wrapped(|ui| {
                                                render_style_pill(ui, run.style_id, &run.style_name);
                                                color_pill(
                                                    ui,
                                                    &format!("★{} · Pot. Lv{}", run.rarity, run.talent_level),
                                                    p.pill_neutral_bg,
                                                    p.pill_neutral_fg,
                                                );
                                            });
                                            ui.add_space(4.0);
                                            let g_txt = if run.growth_summary.is_empty() { "—" } else { &run.growth_summary };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(i18n::tf("modal.growth", &[g_txt]))
                                                        .size(11.5)
                                                        .color(p.text_muted),
                                                )
                                                .wrap(),
                                            );
                                            ui.label(
                                                RichText::new(i18n::tf("modal.tt_score", &[&fmt_num(run.expected_tt_score)]))
                                                    .strong()
                                                    .size(14.5)
                                                    .color(p.accent_red_text),
                                            );
                                            if run.score_breakdown.score_range_high > 0.0 {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(i18n::tf(
                                                            "modal.sp_budget_range",
                                                            &[
                                                                &fmt_num(run.score_breakdown.score_range_low),
                                                                &fmt_num(run.score_breakdown.score_range_high),
                                                                &run.score_breakdown.estimated_sp_budget.to_string(),
                                                            ],
                                                        ))
                                                        .size(11.0)
                                                        .color(p.text_muted),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        });
                                    });
                            });

                            ui.add_space(8.0);

                            // Right hero stats/aptitudes/breakdown
                            ui.allocate_ui_with_layout(Vec2::new(right_col_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_max_width(right_col_w);
                                card_box(ui, |ui| {
                                    let ap = &run.all_aptitudes;
                                    let active_surf = if run.category_index == 4 { "Dirt" } else { "Turf" };
                                    let active_dist = match run.category_index {
                                        0 => "Short",
                                        2 => "Medium",
                                        3 => "Long",
                                        _ => "Mile",
                                    };
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(i18n::t("modal.label.surface")).size(12.0).color(p.text_muted));
                                        apt_chip(ui, "Turf", ap.get("Turf").map(|s| s.as_str()).unwrap_or(&run.surface_apt), active_surf == "Turf");
                                        apt_chip(ui, "Dirt", ap.get("Dirt").map(|s| s.as_str()).unwrap_or(&run.surface_apt), active_surf == "Dirt");
                                        ui.add_space(6.0);
                                        ui.label(RichText::new(i18n::t("modal.label.distance")).size(12.0).color(p.text_muted));
                                        for d in ["Short", "Mile", "Medium", "Long"] {
                                            let lbl = if d == "Medium" { "Med" } else { d };
                                            apt_chip(ui, lbl, ap.get(d).map(|s| s.as_str()).unwrap_or("?"), active_dist == d);
                                        }
                                        ui.add_space(6.0);
                                        ui.label(RichText::new(i18n::t("modal.label.style")).size(12.0).color(p.text_muted));
                                        for st in ["Front", "Pace", "Late", "End"] {
                                            apt_chip(ui, st, ap.get(st).map(|s| s.as_str()).unwrap_or("?"), run.style_name == st);
                                        }
                                    });

                                    ui.add_space(8.0);
                                    ui.columns(5, |cols| {
                                        for (idx, (stat_key, def_cap)) in [
                                            ("Speed", 1500),
                                            ("Stamina", 1400),
                                            ("Power", 1500),
                                            ("Guts", 1300),
                                            ("Wit", 1300),
                                        ]
                                        .iter()
                                        .enumerate()
                                        {
                                            let proj = run.projected_stats.get(*stat_key).copied().unwrap_or(0);
                                            let target = run.target_stats.get(*stat_key).copied().unwrap_or(0);
                                            let cap = run.scenario_caps.get(*stat_key).copied().unwrap_or(*def_cap);
                                            render_stat_bar(&mut cols[idx], stat_key, proj, target, cap);
                                        }
                                    });

                                    ui.add_space(8.0);
                                    let bd = &run.score_breakdown;
                                    ui.columns(6, |cols| {
                                        bd_cell(&mut cols[0], &i18n::t("modal.bd.finish"), &fmt_num(bd.placement_pts), false);
                                        bd_cell(&mut cols[1], &i18n::tf("modal.bd.skills", &[&bd.expected_skill_procs.to_string()]), &fmt_num(bd.skill_activation_pts), false);
                                        bd_cell(&mut cols[2], &i18n::t("modal.bd.positioning"), &fmt_num(bd.good_positioning_pts), false);
                                        bd_cell(&mut cols[3], &i18n::t("modal.bd.start_time"), &fmt_num(bd.start_and_time_pts), false);
                                        bd_cell(&mut cols[4], &i18n::t("modal.bd.wit_ace"), &format!("{}% / +{}", bd.projected_wit_proc_pct, fmt_num(bd.ace_bonus_pts)), false);
                                        let eff_mult = self.core.plan.team_score_multiplier + if run.is_ace { 0.10 } else { 0.0 };
                                        bd_cell(&mut cols[5], &i18n::tf("modal.bd.total", &[&format!("{:.3}", eff_mult)]), &fmt_num(bd.multiplied_total_pts), true);
                                    });

                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(i18n::t("modal.unique_skill")).strong());
                                        if let Some(rect) = render_skill_chip_btn(ui, ctx, &mut self.img_cache, run.unique_skill_icon_id, &run.unique_skill_name) {
                                            clicked_skill = Some((run.unique_skill_id, rect));
                                        }
                                        ui.label(
                                            RichText::new(i18n::tf("modal.unique_reliability", &[&run.unique_reliability.to_string()]))
                                                .size(12.0)
                                                .color(p.text_muted),
                                        );
                                    });
                                    if !run.build_notes.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&run.build_notes)
                                                    .size(12.0)
                                                    .color(p.text_muted),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    if !run.awakening_unlock_items.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(i18n::t("modal.awakening_unlocks")).size(12.0).color(p.accent_red_text));
                                            for aw in &run.awakening_unlock_items {
                                                let lbl = format!("{} ({})", aw.name, aw.source);
                                                if let Some(rect) = render_skill_chip_btn(ui, ctx, &mut self.img_cache, aw.icon_id, &lbl) {
                                                    clicked_skill = Some((aw.skill_id, rect));
                                                }
                                            }
                                        });
                                    } else if !run.awakening_notes.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("★ {}", run.awakening_notes.join(" · ")))
                                                    .size(12.0)
                                                    .color(p.accent_red_text),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                            });
                        });

                        ui.add_space(10.0);

                        // 1B. DIFF: CURRENT VETERAN vs TARGET BUILD
                        if let Some(cur_vet) = self.find_matching_veteran(&run) {
                            card_box(ui, |ui| {
                                let d_tt = (run.expected_tt_score - cur_vet.estimated_tt_score).round();
                                let d_rank = run.projected_rank_score - cur_vet.rank_score;
                                row_split_right(
                                    ui,
                                    22.0,
                                    |ui| {
                                        let col = if d_tt >= 0.0 { p.accent_green_text } else { p.error_text };
                                        ui.label(
                                            RichText::new(format!(
                                                "{}{} TT",
                                                if d_tt >= 0.0 { "+" } else { "" },
                                                fmt_num(d_tt)
                                            ))
                                            .strong()
                                            .size(13.0)
                                            .color(col),
                                        );
                                    },
                                    |ui| {
                                        ui.label(
                                            RichText::new(i18n::tf(
                                                "modal.diff.title",
                                                &[&cur_vet.name, &cur_vet.rank_score.to_string(), &format!("{}{}", if d_rank >= 0 { "+" } else { "" }, d_rank)],
                                            ))
                                            .strong()
                                            .size(13.0),
                                        );
                                    },
                                );
                                ui.add_space(4.0);
                                ui.columns(6, |cols| {
                                    for (idx, (sk, v_val)) in [
                                        ("Speed", cur_vet.speed),
                                        ("Stamina", cur_vet.stamina),
                                        ("Power", cur_vet.power),
                                        ("Guts", cur_vet.guts),
                                        ("Wit", cur_vet.wiz),
                                    ]
                                    .iter()
                                    .enumerate()
                                    {
                                        let p_val = run.projected_stats.get(*sk).copied().unwrap_or(0);
                                        let dv = p_val - *v_val;
                                        let dcol = if dv >= 0 { p.accent_green_text } else { p.error_text };
                                        cols[idx].vertical(|ui| {
                                            ui.label(RichText::new(*sk).size(10.5).color(p.text_muted));
                                            ui.label(
                                                RichText::new(format!("{} -> {} ({}{})", v_val, p_val, if dv >= 0 { "+" } else { "" }, dv))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(dcol),
                                            );
                                        });
                                    }
                                    let d_procs = ((run.score_breakdown.expected_skill_procs - cur_vet.score_breakdown.expected_skill_procs) * 10.0).round() / 10.0;
                                    cols[5].vertical(|ui| {
                                        ui.label(RichText::new(i18n::t("modal.diff.procs")).size(10.5).color(p.text_muted));
                                        ui.label(
                                            RichText::new(format!(
                                                "{:.1} -> {:.1} ({}{:.1})",
                                                cur_vet.score_breakdown.expected_skill_procs,
                                                run.score_breakdown.expected_skill_procs,
                                                if d_procs >= 0.0 { "+" } else { "" },
                                                d_procs
                                            ))
                                            .strong()
                                            .size(11.0)
                                            .color(if d_procs >= 0.0 { p.accent_green_text } else { p.error_text }),
                                        );
                                    });
                                });
                            });
                            ui.add_space(10.0);
                        }

                        ui.add_space(10.0);

                        // Modal Sub-Tab Switcher
                        ui.horizontal_wrapped(|ui| {
                            if tab_pill_btn(ui, &i18n::t("modal.tab.deck"), self.modal_subtab == ModalSubTab::Deck).clicked() {
                                self.modal_subtab = ModalSubTab::Deck;
                                self.selected_skill_id = None;
                                self.selected_skill_anchor = None;
                            }
                            if tab_pill_btn(
                                ui,
                                &i18n::tf("modal.tab.skills", &[&run.recommended_skills.len().to_string()]),
                                self.modal_subtab == ModalSubTab::Skills,
                            )
                            .clicked()
                            {
                                self.modal_subtab = ModalSubTab::Skills;
                            }
                            if tab_pill_btn(ui, &i18n::t("modal.tab.legacy"), self.modal_subtab == ModalSubTab::Legacy).clicked() {
                                self.modal_subtab = ModalSubTab::Legacy;
                                self.selected_skill_id = None;
                                self.selected_skill_anchor = None;
                            }
                        });
                        ui.add_space(8.0);

                        // 2. SUPPORT DECK (2 rows x 3 cards with covers + What-If sandbox + scenario comparison)
                        if self.modal_subtab == ModalSubTab::Deck {
                        card_box(ui, |ui| {
                            row_split_right(
                                ui,
                                24.0,
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(i18n::tf("modal.deck.summary_line", &[&run.deck.deck_score.to_string()]))
                                                .size(12.0)
                                                .color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                },
                                |ui| {
                                    ui.label(RichText::new(i18n::tf("modal.deck.title", &[&run.deck.deck_pattern])).strong().size(15.5));
                                    render_scenario_badge(ui, run.deck.scenario_id, &run.deck.scenario_short_name);
                                },
                            );
                            if !run.deck.scenario_bonus_summary.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&run.deck.scenario_bonus_summary)
                                            .size(12.0)
                                            .color(p.text_muted),
                                    )
                                    .wrap(),
                                );
                            }
                            if !run.scenario_reason.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&run.scenario_reason)
                                            .size(12.0)
                                            .color(p.text_muted),
                                    )
                                    .wrap(),
                                );
                            }
                            ui.add_space(6.0);

                            // Interactive What-If Sandbox Toolbar (Style + Card Swaps)
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(i18n::t("modal.whatif.title")).strong().size(12.0).color(p.accent_green_text));
                                let active_st = self.whatif_style.unwrap_or(run.style_id);
                                for (sid, sname) in [(1, "Front"), (2, "Pace"), (3, "Late"), (4, "End")] {
                                    let sel = active_st == sid;
                                    if tab_pill_btn(ui, sname, sel).clicked() {
                                        self.whatif_style = if sid == run.style_id { None } else { Some(sid) };
                                        whatif_changed = true;
                                    }
                                }
                                let cfg_ov = self.core.config.style_overrides.get(slot_key).copied();
                                if let Some(ws) = self.whatif_style {
                                    if cfg_ov != Some(ws) && btn_primary(ui, &i18n::t("modal.whatif.save_style")).clicked() {
                                        save_style_override = Some(ws);
                                    }
                                } else if cfg_ov.is_some() && btn_secondary(ui, &i18n::t("modal.whatif.clear_style")).clicked() {
                                    save_style_override = Some(0);
                                }
                                if self.whatif_style.is_some() || !self.whatif_swaps.is_empty() {
                                    if btn_secondary(ui, &i18n::t("modal.whatif.reset")).clicked() {
                                        reset_whatif = true;
                                    }
                                }
                            });

                            if let Some(wi) = &self.whatif_cache {
                                ui.add_space(4.0);
                                egui::Frame::new()
                                    .fill(p.accent_green_soft_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent_green_soft_border))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(i18n::t("modal.whatif.preview")).strong().size(12.0).color(p.accent_green_text));
                                            let dcol = if wi.delta_tt >= 0.0 { p.accent_green_text } else { p.error_text };
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · TT {} ({}{}) · Rank {} ({}{}) · SP {} · Wit {}%",
                                                    wi.style_name,
                                                    fmt_num(wi.tt_score),
                                                    if wi.delta_tt >= 0.0 { "+" } else { "" },
                                                    fmt_num(wi.delta_tt),
                                                    wi.rank_score,
                                                    if wi.delta_rank >= 0 { "+" } else { "" },
                                                    wi.delta_rank,
                                                    wi.sp_budget,
                                                    wi.wit_proc_pct
                                                ))
                                                .strong()
                                                .size(12.0)
                                                .color(dcol),
                                            );
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            for k in ["Speed", "Stamina", "Power", "Guts", "Wit"] {
                                                let v = wi.stats.get(k).copied().unwrap_or(0);
                                                let dv = wi.delta_stats.get(k).copied().unwrap_or(0);
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{} {} ({}{})",
                                                        &k[..3],
                                                        v,
                                                        if dv >= 0 { "+" } else { "" },
                                                        dv
                                                    ))
                                                    .size(11.0)
                                                    .color(if dv >= 0 { p.accent_green_text } else { p.error_text }),
                                                );
                                            }
                                        });
                                    });
                            }
                            ui.add_space(6.0);

                            let active_deck_cards: Vec<(usize, DeckCardEntry)> = self
                                .whatif_cache
                                .as_ref()
                                .map(|w| w.deck_cards.iter().cloned().enumerate().collect())
                                .unwrap_or_else(|| run.deck.cards.iter().cloned().enumerate().collect());

                            for chunk in active_deck_cards.chunks(3) {
                                ui.columns(3, |cols| {
                                    for (col_idx, (deck_idx, dc)) in chunk.iter().enumerate() {
                                        let deck_idx = *deck_idx;
                                        let ui = &mut cols[col_idx];
                                        let is_swapped = self.whatif_swaps.contains_key(&deck_idx);
                                        let bg = if dc.is_borrow { p.borrow_card_bg } else { p.subcard_bg };
                                        let brd = if is_swapped {
                                            p.accent_green
                                        } else if dc.is_borrow {
                                            p.accent_red
                                        } else {
                                            p.border
                                        };
                                        egui::Frame::new()
                                            .fill(bg)
                                            .stroke(Stroke::new(if is_swapped { 1.5_f32 } else { 1.0_f32 }, brd))
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::same(10))
                                            .show(ui, |ui| {
                                                let card_inner_w = ui.available_width();
                                                let det_w = (card_inner_w - 70.0 - 8.0).max(90.0);
                                                ui.horizontal_top(|ui| {
                                                    ui.allocate_ui_with_layout(Vec2::new(68.0, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                                                        if let Some(tex) = self.img_cache.get(ImageKey::Support(dc.support_card_id), ctx) {
                                                            let img = egui::Image::new((tex.id(), tex.size_vec2()))
                                                                .fit_to_exact_size(Vec2::new(64.0, 84.0));
                                                            ui.add(img);
                                                        } else {
                                                            placeholder_box(ui, Vec2::new(64.0, 84.0));
                                                        }
                                                        color_pill(ui, &dc.type_name, support_type_color(&dc.type_name), Color32::WHITE);
                                                    });
                                                    ui.allocate_ui_with_layout(Vec2::new(det_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                                        ui.vertical(|ui| {
                                                            ui.add(egui::Label::new(RichText::new(&dc.name).strong().size(12.5)).wrap());
                                                            ui.horizontal_wrapped(|ui| {
                                                                if dc.is_borrow {
                                                                    color_pill(ui, "BORROW", p.accent_red_pill_bg, p.accent_red_text);
                                                                } else {
                                                                    color_pill(ui, &i18n::t("modal.deck.own_badge"), p.pill_neutral_bg, p.pill_neutral_fg);
                                                                }
                                                                if is_swapped {
                                                                    color_pill(ui, "What-If", p.accent_green_pill_bg, p.accent_green_text);
                                                                }
                                                                if btn_secondary(ui, "⇄").on_hover_text(i18n::t("modal.whatif.swap_tip")).clicked() {
                                                                    if self.whatif_picker_slot == Some(deck_idx) {
                                                                        self.whatif_picker_slot = None;
                                                                    } else {
                                                                        self.whatif_picker_slot = Some(deck_idx);
                                                                        self.whatif_picker_search.clear();
                                                                    }
                                                                }
                                                            });
                                                            let pips: String = (0..4).map(|k| if k < dc.limit_break { '♦' } else { '◇' }).collect();
                                                            ui.label(
                                                                RichText::new(format!("{}  {}  Lv{} · {}", dc.rarity_label, pips, dc.level, dc.score))
                                                                    .size(11.5)
                                                                    .color(p.accent_red_text),
                                                            );
                                                            if !dc.scenario_bonus_note.is_empty() {
                                                                color_pill(ui, &dc.scenario_bonus_note, p.pill_purple_bg, p.pill_purple_fg);
                                                            }
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&dc.reason)
                                                                        .size(11.0)
                                                                        .color(p.text_muted),
                                                                )
                                                                .wrap(),
                                                            );
                                                        });
                                                    });
                                                });
                                                ui.add_space(4.0);
                                                ui.columns(4, |mc| {
                                                    dm_cell(&mut mc[0], &i18n::t("modal.deck.cell_friend"), &format!("+{}%", dc.friendship_bonus));
                                                    dm_cell(&mut mc[1], &i18n::t("modal.deck.cell_train_eff"), &format!("+{}%", dc.training_eff));
                                                    dm_cell(&mut mc[2], &i18n::t("modal.deck.cell_spec"), &format!("{}", dc.specialty_priority));
                                                    dm_cell(&mut mc[3], &i18n::t("modal.deck.cell_race_sp"), &format!("{}%/+{}", dc.race_bonus, dc.skill_point_bonus));
                                                });
                                                ui.columns(4, |mc| {
                                                    dm_cell(&mut mc[0], &i18n::t("modal.deck.cell_mood"), &format!("+{}%", dc.mood_effect));
                                                    dm_cell(&mut mc[1], &i18n::t("modal.deck.cell_hint_lv"), &format!("+{}", dc.hint_levels));
                                                    dm_cell(&mut mc[2], &i18n::t("modal.deck.cell_stats"), &dc.stat_bonus_text);
                                                    dm_cell(&mut mc[3], &i18n::t("modal.deck.cell_score"), &format!("{}", dc.score));
                                                });
                                                if !dc.key_skill_tiers.is_empty() {
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        for sk in &dc.key_skill_tiers {
                                                            let (bg, fg) = if sk.color_tier == "gold" {
                                                                (Color32::from_rgb(245, 190, 24), Color32::from_rgb(69, 26, 3))
                                                            } else {
                                                                (Color32::from_rgb(226, 232, 240), Color32::from_rgb(15, 23, 42))
                                                            };
                                                            if let Some(rect) = mini_skill_button(ui, ctx, &mut self.img_cache, sk.icon_id, &sk.name, bg, fg) {
                                                                clicked_skill = Some((sk.skill_id, rect));
                                                            }
                                                        }
                                                    });
                                                }
                                                if dc.is_borrow {
                                                    if !dc.borrow_friends.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(i18n::tf("modal.deck.borrow_friends", &[&dc.borrow_friends.join("; ")]))
                                                                    .size(11.5)
                                                                    .color(p.accent_green_text),
                                                            )
                                                            .wrap(),
                                                        );
                                                    }
                                                    ui.add_space(4.0);
                                                    let b_lbl = if self.borrow_searching && self.borrow_search_sc_id == dc.support_card_id {
                                                        i18n::t("modal.deck.borrow_searching")
                                                    } else {
                                                        i18n::t("modal.deck.borrow_find")
                                                    };
                                                    if btn_amber_enabled(
                                                        ui,
                                                        !(self.borrow_searching && self.borrow_search_sc_id == dc.support_card_id),
                                                        &b_lbl,
                                                    )
                                                    .clicked()
                                                    {
                                                        do_search_borrow = Some(dc.support_card_id);
                                                    }
                                                    if self.borrow_search_sc_id == dc.support_card_id && !self.borrow_status.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&self.borrow_status)
                                                                    .size(11.5)
                                                                    .color(p.text_muted),
                                                            )
                                                            .wrap(),
                                                        );
                                                        for h in self.borrow_holders.iter().take(8) {
                                                            ui.horizontal_wrapped(|ui| {
                                                                if h.is_friend {
                                                                    color_pill(ui, &i18n::t("modal.deck.friend_badge"), p.accent_green_pill_bg, p.accent_green_text);
                                                                }
                                                                let fol = if h.follower_num >= 0 { format!(" · Fol:{}", h.follower_num) } else { String::new() };
                                                                ui.label(RichText::new(format!("{} · LB{}{}", h.trainer_name, h.limit_break, fol)).size(11.5));
                                                                if btn_copy_chip(ui, &format!("ID: {}", h.account_id)).clicked() {
                                                                    copy_req = Some((h.account_id.clone(), "Trainer ID"));
                                                                }
                                                            });
                                                        }
                                                    }
                                                }
                                            });
                                    }
                                });
                                ui.add_space(6.0);
                            }

                            if let Some(pick_slot) = self.whatif_picker_slot {
                                let is_borrow_slot = run.deck.cards.get(pick_slot).is_some_and(|c| c.is_borrow);
                                egui::Frame::new()
                                    .fill(p.inset_bg)
                                    .stroke(Stroke::new(1.0_f32, p.accent_green))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        row_split_right(
                                            ui,
                                            24.0,
                                            |ui| {
                                                if btn_secondary(ui, "✕").clicked() {
                                                    self.whatif_picker_slot = None;
                                                }
                                            },
                                            |ui| {
                                                ui.label(
                                                    RichText::new(i18n::tf(
                                                        "modal.whatif.pick_title",
                                                        &[&(pick_slot + 1).to_string(), if is_borrow_slot { "BORROW" } else { "Own" }],
                                                    ))
                                                    .strong()
                                                    .size(12.5),
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.whatif_picker_search)
                                                        .desired_width(220.0)
                                                        .hint_text(i18n::t("modal.whatif.search_hint")),
                                                );
                                            },
                                        );
                                        ui.add_space(6.0);
                                        let q = self.whatif_picker_search.trim().to_lowercase();
                                        let used_ids: HashSet<i32> = active_deck_cards
                                            .iter()
                                            .filter(|(i, _)| *i != pick_slot)
                                            .map(|(_, c)| c.support_card_id)
                                            .collect();
                                        egui::ScrollArea::vertical()
                                            .id_salt("whatif_picker_scroll")
                                            .max_height(180.0)
                                            .show(ui, |ui| {
                                                if is_borrow_slot {
                                                    let mut cands: Vec<&MasterSupportCard> = self
                                                        .core
                                                        .master
                                                        .support_cards
                                                        .values()
                                                        .filter(|m| {
                                                            m.rarity == 3
                                                                && !used_ids.contains(&m.support_card_id)
                                                                && (q.is_empty()
                                                                    || m.full_name.to_lowercase().contains(&q)
                                                                    || m.type_name().to_lowercase().contains(&q))
                                                        })
                                                        .collect();
                                                    cands.sort_by(|a, b| a.full_name.cmp(&b.full_name));
                                                    for msc in cands.into_iter().take(40) {
                                                        let lbl = format!("[{}] {} (MLB Lv50)", msc.type_name(), msc.full_name);
                                                        if ui.selectable_label(false, lbl).clicked() {
                                                            self.whatif_swaps.insert(pick_slot, (msc.support_card_id, true));
                                                            self.whatif_picker_slot = None;
                                                            whatif_changed = true;
                                                        }
                                                    }
                                                } else {
                                                    for osc in self.core.account.owned_supports.iter() {
                                                        if used_ids.contains(&osc.support_card_id) {
                                                            continue;
                                                        }
                                                        let oname = osc.master.full_name.as_str();
                                                        let otype = osc.master.type_name();
                                                        if !q.is_empty()
                                                            && !oname.to_lowercase().contains(&q)
                                                            && !otype.to_lowercase().contains(&q)
                                                        {
                                                            continue;
                                                        }
                                                        let lbl = format!(
                                                            "[{}] {} · LB{} Lv{} ({:.0})",
                                                            otype, oname, osc.limit_break, osc.level, osc.general_score
                                                        );
                                                        if ui.selectable_label(false, lbl).clicked() {
                                                            self.whatif_swaps.insert(pick_slot, (osc.support_card_id, false));
                                                            self.whatif_picker_slot = None;
                                                            whatif_changed = true;
                                                        }
                                                    }
                                                }
                                            });
                                    });
                                ui.add_space(6.0);
                            }

                            if !run.scenario_comparisons.is_empty() {
                                ui.add_space(8.0);
                                ui.label(RichText::new(i18n::t("modal.scen.title")).strong().size(13.0));
                                egui::ScrollArea::horizontal()
                                    .id_salt("scen_cmp_scroll")
                                    .max_width((content_w - 28.0).max(300.0))
                                    .show(ui, |ui| {
                                    egui::Grid::new("scen_cmp_grid")
                                        .striped(true)
                                        .spacing([16.0, 5.0])
                                        .show(ui, |ui| {
                                            let vs_hdr = format!("vs {}", self.core.plan.latest_scenario_name);
                                            for hdr in [
                                                i18n::t("modal.scen.col.scenario"),
                                                i18n::t("modal.scen.col.deck"),
                                                i18n::t("modal.scen.col.borrow"),
                                                i18n::t("modal.scen.col.stats"),
                                                i18n::t("modal.scen.col.skills"),
                                                i18n::t("modal.scen.col.score"),
                                                vs_hdr,
                                            ] {
                                                ui.add(egui::Label::new(RichText::new(hdr).strong().size(12.0).color(p.text_muted)).extend());
                                            }
                                            ui.end_row();
                                            for sc in &run.scenario_comparisons {
                                                ui.horizontal(|ui| {
                                                    render_scenario_badge(ui, sc.scenario_id, &sc.short_name);
                                                    if sc.is_recommended {
                                                        color_pill(ui, &i18n::t("modal.scen.selected"), p.accent_green_pill_bg, p.accent_green_text);
                                                    }
                                                });
                                                ui.add(egui::Label::new(RichText::new(&sc.deck_pattern).size(12.0)).extend());
                                                ui.add(egui::Label::new(RichText::new(&sc.borrow_name).size(12.0)).extend());
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{}/{}/{}/{}/{}",
                                                            sc.projected_speed, sc.projected_stamina, sc.projected_power, sc.projected_guts, sc.projected_wit
                                                        ))
                                                        .size(12.0),
                                                    )
                                                    .extend(),
                                                );
                                                ui.add(egui::Label::new(RichText::new(format!("~{}", sc.skill_budget_count)).size(12.0)).extend());
                                                ui.add(egui::Label::new(RichText::new(fmt_num(sc.expected_tt_score)).strong().size(12.0)).extend());
                                                if sc.is_latest {
                                                    ui.add(egui::Label::new(RichText::new(i18n::t("modal.scen.baseline")).size(12.0).color(p.text_muted)).extend());
                                                } else {
                                                    let d = sc.diff_vs_latest.round() as i32;
                                                    let col = if d > 0 { p.accent_green_text } else { p.error_text };
                                                    ui.add(egui::Label::new(RichText::new(format!("{}{}", if d >= 0 { "+" } else { "" }, d)).size(12.0).color(col)).extend());
                                                }
                                                ui.end_row();
                                            }
                                        });
                                });
                            }
                        });
                        }

                        // 3. RECOMMENDED SKILLS IN GAME COLORS
                        if self.modal_subtab == ModalSubTab::Skills && !run.recommended_skills.is_empty() {
                            card_box(ui, |ui| {
                                ui.label(RichText::new(i18n::t("modal.skills.title")).strong().size(15.5));
                                ui.label(
                                    RichText::new(i18n::t("modal.skills.hint"))
                                        .size(11.5)
                                        .color(p.text_muted),
                                );
                                ui.add_space(8.0);

                                let skill_cols = if content_w >= 1000.0 {
                                    4
                                } else if content_w >= 720.0 {
                                    3
                                } else {
                                    2
                                };
                                for row in run.recommended_skills.chunks(skill_cols) {
                                    ui.columns(skill_cols, |cols| {
                                        for (i, sk) in row.iter().enumerate() {
                                            let is_selected = self.selected_skill_id == Some(sk.skill_id);
                                            if let Some(rect) = render_skill_pill(&mut cols[i], ctx, &mut self.img_cache, sk, is_selected) {
                                                clicked_skill = Some((sk.skill_id, rect));
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }
                            });
                        }

                        // 4. PARENTS (Local P1 + Collapsible Rental P2, natural 50/50 split)
                        if self.modal_subtab == ModalSubTab::Legacy {
                        ui.columns(2, |cols| {
                            // Local Parent 1
                            card_box(&mut cols[0], |ui| {
                                let col_w = ui.available_width();
                                ui.label(RichText::new(i18n::t("modal.legacy.p1_title")).strong().size(15.0));
                                ui.add_space(6.0);
                                if !run.parents.top_local_parent_1.is_empty() {
                                    let cur_id = run.parents.parent_1.as_ref().map(|p| p.trained_chara_id).unwrap_or(0);
                                    let sel_ph = i18n::t("modal.legacy.select_placeholder");
                                    let cur_label = run
                                        .parents
                                        .parent_1
                                        .as_ref()
                                        .map(|p| p.summary.as_str())
                                        .unwrap_or(&sel_ph);
                                    egui::ComboBox::from_id_salt("combo_local_p1")
                                        .selected_text(cur_label)
                                        .truncate()
                                        .width(col_w.max(140.0))
                                        .show_ui(ui, |ui| {
                                            for lp in &run.parents.top_local_parent_1 {
                                                if ui.selectable_label(lp.trained_chara_id == cur_id, &lp.summary).clicked() {
                                                    p1_change = Some(lp.trained_chara_id);
                                                }
                                            }
                                        });
                                    if let Some(p1) = &run.parents.parent_1 {
                                        ui.add_space(6.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for t in &p1.blue_tags {
                                                color_pill(ui, t, p.pill_blue_bg, p.pill_blue_fg);
                                            }
                                            for t in &p1.pink_tags {
                                                color_pill(ui, t, p.pill_pink_bg, p.pill_pink_fg);
                                            }
                                            for t in &p1.white_tags {
                                                color_pill(ui, t, p.pill_neutral_bg, p.pill_neutral_fg);
                                            }
                                        });
                                    }
                                } else {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(i18n::t("modal.legacy.no_veterans"))
                                                .color(p.text_muted),
                                        )
                                        .wrap(),
                                    );
                                }
                            });

                            // Rental Parent 2 (uma.moe) - collapsible to 1 best candidate
                            card_box(&mut cols[1], |ui| {
                                let slot_searching = self.slot_searching;
                                row_split_right(
                                    ui,
                                    26.0,
                                    |ui| {
                                        let btn_lbl = if slot_searching {
                                            i18n::t("modal.legacy.searching")
                                        } else {
                                            i18n::t("modal.legacy.find_umamoe")
                                        };
                                        if btn_amber_enabled(ui, !slot_searching, &btn_lbl).clicked() {
                                            do_search_slot = true;
                                        }
                                    },
                                    |ui| {
                                        ui.add(egui::Label::new(RichText::new(i18n::t("modal.legacy.p2_title")).strong().size(15.0)).truncate());
                                    },
                                );
                                let bp = &run.parents.ideal_parent_2;
                                ui.add(egui::Label::new(RichText::new(&bp.note).size(12.0).color(p.text_muted)).wrap());
                                let aff_suffix = if bp.recommended_parent_chars.is_empty() {
                                    String::new()
                                } else {
                                    let top_list = bp.recommended_parent_chars.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                                    i18n::tf("modal.legacy.top_affinity", &[&top_list])
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::tf("modal.legacy.sparks_prefix", &[&bp.needed_blue_priority, &aff_suffix]))
                                            .size(12.0),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0);
                                // Flexible uma.moe search filter (blue spark + white spark keyword)
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(i18n::t("modal.legacy.filter_blue")).size(11.5).color(p.text_muted));
                                    for (bg, lbl) in [(0, "Auto"), (1, "Spd"), (2, "Sta"), (3, "Pow"), (4, "Gut"), (5, "Wit")] {
                                        if tab_pill_btn(ui, lbl, self.umamoe_filter_blue == bg).clicked() {
                                            self.umamoe_filter_blue = bg;
                                        }
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(i18n::t("modal.legacy.filter_white")).size(11.5).color(p.text_muted));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.umamoe_filter_white)
                                            .desired_width(140.0)
                                            .hint_text("Groundwork / URA..."),
                                    );
                                    for preset in ["Groundwork", "URA Finale", "Focus"] {
                                        if ui.small_button(preset).clicked() {
                                            self.umamoe_filter_white = preset.to_string();
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                                egui::Frame::new()
                                    .fill(p.inset_bg)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        row_split_right(
                                            ui,
                                            24.0,
                                            |ui| {
                                                if btn_copy_chip(ui, &i18n::t("modal.legacy.copy_uql")).clicked() {
                                                    copy_req = Some((bp.uql_query.clone(), "UQL"));
                                                }
                                            },
                                            |ui| {
                                                ui.label(RichText::new(i18n::t("modal.legacy.uql_label")).size(10.5).color(p.text_muted));
                                            },
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&bp.uql_query)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(p.uql_text),
                                            )
                                            .wrap(),
                                        );
                                    });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&run.parents.search_status)
                                            .size(11.5)
                                            .color(p.text_muted),
                                    )
                                    .wrap(),
                                );

                                let cands = &run.parents.uma_moe_candidates;
                                if !cands.is_empty() {
                                    let best_key = run
                                        .parents
                                        .selected_rental_parent_2
                                        .as_ref()
                                        .map(|x| x.candidate_key.as_str())
                                        .unwrap_or(&cands[0].candidate_key);
                                    let visible: Vec<&UmaMoeCandidate> = if self.rental_expanded {
                                        cands.iter().collect()
                                    } else {
                                        vec![run.parents.selected_rental_parent_2.as_ref().unwrap_or(&cands[0])]
                                    };

                                    for c in visible {
                                        let is_sel = c.candidate_key == best_key;
                                        ui.add_space(6.0);
                                        egui::Frame::new()
                                            .fill(if is_sel { p.selected_card_bg } else { p.subcard_bg })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if is_sel { p.accent_green } else { p.border },
                                            ))
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::same(8))
                                            .show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(RichText::new(&c.main_name).strong());
                                                    ui.label(RichText::new(format!("({})", c.trainer_name)).color(p.text_muted));
                                                    if c.is_following_friend {
                                                        color_pill(ui, &i18n::t("modal.legacy.friend_badge"), p.accent_green_pill_bg, p.accent_green_text);
                                                    }
                                                    color_pill(
                                                        ui,
                                                        &format!("{} {}", c.affinity_symbol, c.combined_affinity),
                                                        p.accent_red_pill_bg,
                                                        p.accent_red_text,
                                                    );
                                                    if btn_copy_chip(ui, &format!("ID: {}", c.account_id)).clicked() {
                                                        copy_req = Some((c.account_id.clone(), "Trainer ID"));
                                                    }
                                                    let sel_clicked = if is_sel {
                                                        btn_primary(ui, &i18n::t("modal.legacy.selected_btn")).clicked()
                                                    } else {
                                                        btn_secondary(ui, &i18n::t("modal.legacy.select_btn")).clicked()
                                                    };
                                                    if sel_clicked {
                                                        p2_select = Some(c.candidate_key.clone());
                                                    }
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    for t in &c.blue_tags {
                                                        color_pill(ui, t, p.pill_blue_bg, p.pill_blue_fg);
                                                    }
                                                    for t in &c.pink_tags {
                                                        color_pill(ui, t, p.pill_pink_bg, p.pill_pink_fg);
                                                    }
                                                    for t in &c.green_tags {
                                                        color_pill(ui, t, p.accent_green_pill_bg, p.accent_green_text);
                                                    }
                                                    for t in c.white_tags.iter().take(5) {
                                                        color_pill(ui, t, p.pill_neutral_bg, p.pill_neutral_fg);
                                                    }
                                                });
                                                let fol = if c.follower_num >= 0 { c.follower_num.to_string() } else { "?".to_string() };
                                                ui.label(
                                                    RichText::new(i18n::tf(
                                                        "modal.legacy.g1_line",
                                                        &[&c.win_count.to_string(), &c.white_count.to_string(), &fol],
                                                    ))
                                                    .size(11.0)
                                                    .color(p.text_muted),
                                                );
                                            });
                                    }
                                    if cands.len() > 1 {
                                        ui.add_space(6.0);
                                        let lbl = if self.rental_expanded {
                                            i18n::t("modal.legacy.collapse")
                                        } else {
                                            i18n::tf("modal.legacy.expand", &[&(cands.len() - 1).to_string()])
                                        };
                                        if btn_secondary(ui, &lbl).clicked() {
                                            self.rental_expanded = !self.rental_expanded;
                                        }
                                    }
                                }
                            });
                        });
                        }
                    });
            });

        if close_modal {
            self.modal_slot_key = None;
            self.selected_skill_id = None;
            self.selected_skill_anchor = None;
        }
        let just_clicked_skill = clicked_skill.is_some();
        if let Some((sid, rect)) = clicked_skill {
            if sid > 0 {
                let same_widget = self.selected_skill_id == Some(sid)
                    && self
                        .selected_skill_anchor
                        .is_some_and(|a| (a.center() - rect.center()).length() < 4.0);
                if same_widget {
                    self.selected_skill_id = None;
                    self.selected_skill_anchor = None;
                } else {
                    self.selected_skill_id = Some(sid);
                    self.selected_skill_anchor = Some(rect);
                }
            }
        }
        if !close_modal {
            if let (Some(sid), Some(anchor)) = (self.selected_skill_id, self.selected_skill_anchor) {
                if let Some(sk) = find_skill_in_runner(&run, sid) {
                    let pop_w = (screen.width() - 32.0).min(500.0).max(320.0);
                    let est_h = self.skill_popup_height.clamp(160.0, 440.0);
                    let max_x = (screen.right() - pop_w - 14.0).max(screen.left() + 14.0);
                    let pos_x = anchor.left().clamp(screen.left() + 14.0, max_x);
                    let below_y = anchor.bottom() + 6.0;
                    let pos_y = if below_y + est_h <= screen.bottom() - 12.0 {
                        below_y
                    } else {
                        (anchor.top() - est_h - 6.0).max(screen.top() + 12.0)
                    };

                    let mut close_skill_popup = false;
                    let area_resp = egui::Area::new(egui::Id::new("skill_detail_popover"))
                        .order(egui::Order::Tooltip)
                        .fixed_pos(egui::pos2(pos_x, pos_y))
                        .show(ctx, |ui| {
                            egui::Frame::new()
                                .fill(p.popover_bg)
                                .stroke(Stroke::new(1.5_f32, p.accent_green))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(12))
                                .shadow(egui::epaint::Shadow {
                                    offset: [0, 6],
                                    blur: 16,
                                    spread: 0,
                                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                                })
                                .show(ui, |ui| {
                                    let inner_pop_w = (pop_w - 24.0).max(280.0);
                                    ui.set_width(inner_pop_w);
                                    ui.set_max_width(inner_pop_w);

                                    row_split_right_top(
                                        ui,
                                        |ui| {
                                            if btn_secondary(ui, "✕").clicked() {
                                                close_skill_popup = true;
                                            }
                                        },
                                        |ui| {
                                            if let Some(tex) = self.img_cache.get(ImageKey::Skill(sk.icon_id), ctx) {
                                                ui.add(
                                                    egui::Image::new((tex.id(), tex.size_vec2()))
                                                        .fit_to_exact_size(Vec2::new(28.0, 28.0)),
                                                );
                                            }
                                            ui.vertical(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "{}{}",
                                                            sk.name,
                                                            if sk.is_locked { " 🔒" } else { "" }
                                                        ))
                                                        .strong()
                                                        .size(14.5)
                                                        .color(p.text_primary),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.horizontal_wrapped(|ui| {
                                                    let t_lbl = tier_label(&sk.color_tier);
                                                    color_pill(
                                                        ui,
                                                        &t_lbl,
                                                        p.pill_neutral_bg,
                                                        p.pill_neutral_fg,
                                                    );
                                                    color_pill(
                                                        ui,
                                                        &sk.skill_type_label,
                                                        p.pill_blue_bg,
                                                        p.pill_blue_fg,
                                                    );
                                                    color_pill(
                                                        ui,
                                                        &sk.source,
                                                        p.pill_neutral_bg,
                                                        p.pill_neutral_fg,
                                                    );
                                                    if sk.is_locked {
                                                        color_pill(
                                                            ui,
                                                            &i18n::t("modal.skills.need_potential"),
                                                            p.accent_red_pill_bg,
                                                            p.accent_red_text,
                                                        );
                                                    }
                                                });
                                            });
                                        },
                                    );

                                    ui.add_space(6.0);
                                    egui::Frame::new()
                                        .fill(p.accent_green_soft_bg)
                                        .stroke(Stroke::new(1.0_f32, p.accent_green_soft_border))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.set_width((inner_pop_w - 16.0).max(200.0));
                                            ui.label(
                                                RichText::new(i18n::t("modal.skills.mechanics_header"))
                                                    .strong()
                                                    .size(10.5)
                                                    .color(p.accent_green_text),
                                            );
                                            ui.add_space(3.0);
                                            if !sk.effects_text.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(i18n::tf("modal.skills.effect", &[&sk.effects_text])).size(12.0),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                            if !sk.conditions_text.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(i18n::tf("modal.skills.conditions", &[&sk.conditions_text])).size(12.0),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                            if !sk.human_description.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(i18n::tf("modal.skills.summary", &[&sk.human_description])).size(12.0),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                            if !sk.compat_note.is_empty() {
                                                ui.add_space(3.0);
                                                let note_col = if sk.is_sp_trap || sk.condition_pct < 50 {
                                                    p.accent_red_text
                                                } else {
                                                    p.accent_green_text
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!("• {}", sk.compat_note))
                                                            .strong()
                                                            .size(11.5)
                                                            .color(note_col),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        });

                                    ui.add_space(5.0);
                                    egui::Frame::new()
                                        .fill(p.log_bg)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.set_width((inner_pop_w - 16.0).max(200.0));
                                            ui.label(
                                                RichText::new(i18n::t("modal.skills.ingame_header"))
                                                    .strong()
                                                    .size(10.5)
                                                    .color(p.text_muted),
                                            );
                                            ui.add_space(3.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(if sk.description.is_empty() {
                                                        i18n::t("modal.skills.no_desc")
                                                    } else {
                                                        sk.description.clone()
                                                    })
                                                    .size(12.0),
                                                )
                                                .wrap(),
                                            );
                                        });

                                    ui.add_space(6.0);
                                    let wit_txt = if sk.no_wit_check {
                                        i18n::t("modal.skills.wit_no_check")
                                    } else {
                                        format!("{}%", sk.wit_pct)
                                    };
                                    ui.columns(4, |cols| {
                                        bd_cell(&mut cols[0], &i18n::t("modal.skills.col_base"), &sk.base_trigger_pts.to_string(), false);
                                        bd_cell(&mut cols[1], &i18n::t("modal.skills.col_cond"), &format!("{}%", sk.condition_pct), false);
                                        bd_cell(&mut cols[2], &i18n::t("modal.skills.col_wit"), &wit_txt, false);
                                        bd_cell(
                                            &mut cols[3],
                                            &i18n::t("modal.skills.col_proc"),
                                            &format!("{}% · ~{}", sk.reliability_pct, sk.expected_tt_score),
                                            true,
                                        );
                                    });
                                    ui.add_space(4.0);
                                    let sp_val = if sk.is_own_unique || sk.total_sp_cost == 0 {
                                        i18n::t("modal.skills.sp_free")
                                    } else {
                                        i18n::tf(
                                            "modal.skills.sp_hint_note",
                                            &[&sk.total_sp_cost.to_string(), &sk.hint_lv3_sp_cost.to_string()],
                                        )
                                    };
                                    let eff_val = if sk.is_own_unique || sk.tt_per_100_sp == 0 {
                                        format!("[{}]", sk.value_tier)
                                    } else {
                                        format!("{} [{}]", sk.tt_per_100_sp, sk.value_tier)
                                    };
                                    ui.columns(2, |cols| {
                                        bd_cell(&mut cols[0], &i18n::t("modal.skills.col_sp"), &sp_val, false);
                                        bd_cell(&mut cols[1], &i18n::t("modal.skills.col_eff"), &eff_val, !sk.is_sp_trap);
                                    });
                                });
                        });

                    let pop_rect = area_resp.response.rect;
                    self.skill_popup_height = pop_rect.height();

                    let pointer_inside = ctx.input(|i| {
                        i.pointer
                            .interact_pos()
                            .or_else(|| i.pointer.hover_pos())
                            .is_some_and(|p| pop_rect.contains(p))
                    });
                    if !just_clicked_skill
                        && !pointer_inside
                        && ctx.input(|i| {
                            i.pointer.primary_clicked()
                                || i.smooth_scroll_delta.y.abs() > 2.0
                                || i.raw_scroll_delta.y.abs() > 2.0
                        })
                    {
                        close_skill_popup = true;
                    }
                    if close_skill_popup {
                        self.selected_skill_id = None;
                        self.selected_skill_anchor = None;
                    }
                }
            }
        }
        if let Some((txt, lbl)) = copy_req {
            self.copy_with_toast(ctx, &txt, lbl);
        }
        if reset_whatif {
            self.whatif_style = None;
            self.whatif_swaps.clear();
            self.whatif_cache = None;
            self.whatif_picker_slot = None;
        } else if whatif_changed {
            if self.whatif_style.is_none() && self.whatif_swaps.is_empty() {
                self.whatif_cache = None;
            } else {
                let team_mult = compute_total_team_multiplier(
                    self.core.plan.support_bonus_pct,
                    self.core.plan.opponent_bonus_pct,
                    self.core.plan.win_streak_bonus_pct,
                );
                let wi = simulate_what_if_build(
                    &self.core.master,
                    &self.core.account,
                    &run,
                    self.whatif_style,
                    &self.whatif_swaps,
                    team_mult,
                );
                self.whatif_cache = Some(wi);
            }
        }
        if let Some(st_val) = save_style_override {
            if st_val == 0 {
                self.core.config.style_overrides.remove(slot_key);
            } else {
                self.core.config.style_overrides.insert(slot_key.to_string(), st_val);
            }
            self.core.save_config();
            self.start_plan_recalc();
        }
        if let Some(p1_id) = p1_change {
            self.core.config.selected_local_parent1.insert(slot_key.to_string(), p1_id);
            self.core.save_config();
            self.start_plan_recalc();
        }
        if let Some(p2_key) = p2_select {
            self.core.config.selected_rental_parent2.insert(slot_key.to_string(), p2_key);
            self.core.save_config();
            self.start_plan_recalc();
        }
        if do_search_slot && !self.slot_searching {
            self.slot_searching = true;
            let umamoe = Arc::clone(&self.core.umamoe);
            let master = Arc::clone(&self.core.master);
            let api_key = self.core.config.uma_moe_api_key.clone();
            let friend_ids: HashSet<i64> = self.core.account.friend_viewer_ids.iter().copied().collect();
            let tx = self.bg_tx.clone();
            let run_clone = run.clone();
            let sk_clone = slot_key.to_string();
            let filter_opt = if self.umamoe_filter_blue > 0 || !self.umamoe_filter_white.trim().is_empty() {
                Some(UmaMoeSearchFilter {
                    blue_group: self.umamoe_filter_blue,
                    min_blue_stars: 6,
                    white_keyword: self.umamoe_filter_white.trim().to_string(),
                })
            } else {
                None
            };
            thread::spawn(move || {
                let (cands, msg) = umamoe.search_rental_parents_with_filter(
                    &master,
                    &run_clone,
                    &api_key,
                    &friend_ids,
                    filter_opt.as_ref(),
                );
                let _ = tx.send(BgMsg::SlotSearched { slot_key: sk_clone, cands, msg });
            });
        }
        if let Some(sc_id) = do_search_borrow {
            self.borrow_searching = true;
            self.borrow_search_sc_id = sc_id;
            let umamoe = Arc::clone(&self.core.umamoe);
            let api_key = self.core.config.uma_moe_api_key.clone();
            let acc = self.core.account.clone();
            let tx = self.bg_tx.clone();
            thread::spawn(move || {
                let (holders, msg) = umamoe.search_support_borrow_holders(sc_id, &api_key, &acc);
                let _ = tx.send(BgMsg::SupportSearched { sc_id, holders, msg });
            });
        }
    }

    fn find_matching_veteran(&self, run: &RunnerPlan) -> Option<CurrentRunnerEntry> {
        find_matching_veteran_in(&self.core.plan.current_team, run)
    }

}

fn slot_readiness_in(ct: &CurrentTeamPlan, run: &RunnerPlan) -> Option<(i32, f64)> {
    let cur = find_matching_veteran_in(ct, run)?;
    let pct = ((cur.estimated_tt_score / run.expected_tt_score.max(1.0)) * 100.0).round() as i32;
    let delta = (cur.estimated_tt_score - run.expected_tt_score).round();
    Some((pct.clamp(0, 150), delta))
}

fn find_matching_veteran_in(ct: &CurrentTeamPlan, run: &RunnerPlan) -> Option<CurrentRunnerEntry> {
    let mut by_slot: Option<CurrentRunnerEntry> = None;
    for (c_idx, cp) in ct.categories.iter().enumerate() {
        for r in &cp.runners {
            if r.chara_id == run.chara_id && c_idx == run.category_index {
                return Some(r.clone());
            }
            if r.chara_id == run.chara_id && by_slot.is_none() {
                by_slot = Some(r.clone());
            } else if r.slot_key == run.slot_key && by_slot.is_none() {
                by_slot = Some(r.clone());
            }
        }
    }
    by_slot
}

impl UmaBestApp {

    fn render_lb_spikes_popover(&mut self, ctx: &egui::Context, just_clicked_btn: bool) {
        let p = theme::palette();
        let screen = ctx.screen_rect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_lb_spikes_popup = false;
            return;
        }
        let anchor = self.lb_popup_anchor.unwrap_or_else(|| {
            egui::Rect::from_min_size(egui::pos2(screen.right() - 420.0, screen.top() + 48.0), Vec2::new(120.0, 28.0))
        });
        let pop_w = (screen.width() - 28.0).min(470.0).max(300.0);
        let pos_x = (anchor.right() - pop_w).clamp(screen.left() + 12.0, (screen.right() - pop_w - 12.0).max(screen.left() + 12.0));
        let pos_y = anchor.bottom() + 6.0;
        let mut close_req = false;

        let area_resp = egui::Area::new(egui::Id::new("lb_spikes_popover"))
            .order(egui::Order::Tooltip)
            .fixed_pos(egui::pos2(pos_x, pos_y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.popover_bg)
                    .stroke(Stroke::new(1.5_f32, p.accent_green))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                    })
                    .show(ui, |ui| {
                        let inner_w = (pop_w - 24.0).max(260.0);
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        row_split_right(
                            ui,
                            24.0,
                            |ui| {
                                if btn_secondary(ui, "✕").clicked() {
                                    close_req = true;
                                }
                            },
                            |ui| {
                                ui.label(RichText::new(i18n::t("lb_spike.title")).strong().size(13.5).color(p.accent_green_text));
                            },
                        );
                        ui.add(egui::Label::new(RichText::new(i18n::t("lb_spike.subtitle")).size(11.0).color(p.text_muted)).wrap());
                        ui.add_space(6.0);

                        egui::ScrollArea::vertical()
                            .id_salt("lb_spike_scroll")
                            .max_height(380.0)
                            .show(ui, |ui| {
                                for sp in &self.core.plan.support_lb_spikes {
                                    egui::Frame::new()
                                        .fill(p.subcard_bg)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.set_width((inner_w - 18.0).max(200.0));
                                            ui.horizontal_top(|ui| {
                                                if let Some(tex) = self.img_cache.get(ImageKey::Support(sp.support_card_id), ctx) {
                                                    ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(34.0, 44.0)));
                                                } else {
                                                    placeholder_box(ui, Vec2::new(34.0, 44.0));
                                                }
                                                ui.vertical(|ui| {
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label(RichText::new(&sp.name).strong().size(12.0));
                                                        color_pill(
                                                            ui,
                                                            &format!("+{}%", sp.jump_pct),
                                                            p.accent_green_pill_bg,
                                                            p.accent_green_text,
                                                        );
                                                    });
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} {} · LB{} -> LB{} (Lv{} -> Lv{})",
                                                            sp.rarity_label, sp.type_name, sp.cur_lb, sp.next_lb, sp.cur_level, sp.next_level
                                                        ))
                                                        .size(11.0)
                                                        .color(p.text_secondary),
                                                    );
                                                    if !sp.highlights.is_empty() {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(sp.highlights.join(" · "))
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(p.accent_green_text),
                                                            )
                                                            .wrap(),
                                                        );
                                                    }
                                                });
                                            });
                                        });
                                    ui.add_space(5.0);
                                }
                            });
                    });
            });

        let pop_rect = area_resp.response.rect;
        self.lb_popup_height = pop_rect.height();
        let pointer_inside = ctx.input(|i| {
            i.pointer
                .interact_pos()
                .or_else(|| i.pointer.hover_pos())
                .is_some_and(|pos| pop_rect.contains(pos))
        });
        let primary_clicked = ctx.input(|i| i.pointer.primary_clicked());
        if close_req || (!just_clicked_btn && primary_clicked && !pointer_inside) {
            self.show_lb_spikes_popup = false;
        }
    }

    fn render_veteran_modal(&mut self, ctx: &egui::Context, cat_idx: usize, slot_idx: usize) {
        let p = theme::palette();
        let Some(run) = self
            .core
            .plan
            .current_team
            .categories
            .get(cat_idx)
            .and_then(|c| c.runners.get(slot_idx))
            .cloned()
        else {
            self.modal_vet_key = None;
            return;
        };

        let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut close_modal = false;
        if esc_pressed {
            if self.vet_selected_skill_id.is_some() {
                self.vet_selected_skill_id = None;
                self.vet_selected_skill_anchor = None;
            } else {
                close_modal = true;
            }
        }
        let mut clicked_skill: Option<(i32, egui::Rect)> = None;

        let screen = ctx.screen_rect();
        let modal_w = (screen.width() - 32.0).min(1100.0).max(380.0);
        let modal_h = (screen.height() - 32.0).min(800.0).max(300.0);

        egui::Area::new(egui::Id::new("vet_modal_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(rect, CornerRadius::ZERO, p.backdrop);
                if resp.clicked() {
                    close_modal = true;
                }
            });

        egui::Window::new("veteran_audit_modal")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .max_size(Vec2::new(modal_w, modal_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(p.modal_bg)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                let inner_w = (modal_w - 28.0).max(340.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                row_split_right(
                    ui,
                    30.0,
                    |ui| {
                        if btn_secondary(ui, &i18n::t("modal.close")).clicked() {
                            close_modal = true;
                        }
                    },
                    |ui| {
                        ui.label(RichText::new(&run.name).strong().size(18.0));
                        if run.is_ace {
                            color_pill(ui, &i18n::t("plan.runner.ace"), p.accent_red_pill_bg, p.accent_red_text);
                        }
                        render_style_pill(ui, run.style_id, &run.style_name);
                        ui.label(
                            RichText::new(format!(
                                "{} · Rank {} · TT {}",
                                run.category_name,
                                run.rank_score,
                                fmt_num(run.estimated_tt_score)
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                    },
                );
                ui.separator();

                let content_w = (inner_w - 2.0).max(320.0);
                egui::ScrollArea::vertical()
                    .id_salt("vet_modal_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width(inner_w)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(content_w);
                        ui.set_max_width(content_w);

                        card_box(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                if let Some(tex) = self.img_cache.get(ImageKey::Chara(run.chara_id, run.card_id), ctx) {
                                    ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(82.0, 98.0)));
                                }
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Spd {} · Sta {} · Pow {} · Gut {} · Wit {}   |   Apt: {}/{}/{}",
                                            run.speed, run.stamina, run.power, run.guts, run.wiz, run.surface_apt, run.distance_apt, run.style_apt
                                        ))
                                        .strong()
                                        .size(13.0),
                                    );
                                    ui.add_space(4.0);
                                    let bd = &run.score_breakdown;
                                    ui.columns(5, |cols| {
                                        bd_cell(&mut cols[0], &i18n::t("modal.bd.finish"), &fmt_num(bd.placement_pts), false);
                                        bd_cell(&mut cols[1], &i18n::tf("modal.bd.skills", &[&bd.expected_skill_procs.to_string()]), &fmt_num(bd.skill_activation_pts), false);
                                        bd_cell(&mut cols[2], &i18n::t("modal.bd.positioning"), &fmt_num(bd.good_positioning_pts), false);
                                        bd_cell(&mut cols[3], &i18n::t("modal.bd.start_time"), &fmt_num(bd.start_and_time_pts), false);
                                        bd_cell(&mut cols[4], &i18n::t("vet.modal.wit_rate"), &format!("{}%", bd.projected_wit_proc_pct), true);
                                    });
                                    if !run.warnings.is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(RichText::new(&run.warnings).size(12.0).color(p.error_text));
                                    }
                                });
                            });
                        });

                        ui.add_space(10.0);
                        card_box(ui, |ui| {
                            row_split_right(
                                ui,
                                22.0,
                                |ui| {
                                    if run.dead_skill_count > 0 {
                                        color_pill(
                                            ui,
                                            &i18n::tf("vet.modal.dead_count", &[&run.dead_skill_count.to_string()]),
                                            p.danger_bg,
                                            p.error_text,
                                        );
                                    } else {
                                        color_pill(ui, &i18n::t("vet.modal.all_clean"), p.accent_green_pill_bg, p.accent_green_text);
                                    }
                                },
                                |ui| {
                                    ui.label(
                                        RichText::new(i18n::tf("vet.modal.skills_title", &[&run.skill_details.len().to_string()]))
                                            .strong()
                                            .size(15.0),
                                    );
                                },
                            );
                            ui.add_space(6.0);
                            let cols_n = ((content_w / 250.0).floor() as usize).clamp(1, 4);
                            for chunk in run.skill_details.chunks(cols_n) {
                                ui.columns(cols_n, |cols| {
                                    for (i, sk) in chunk.iter().enumerate() {
                                        let col_ui = &mut cols[i];
                                        let sel = self.vet_selected_skill_id == Some(sk.skill_id);
                                        let (bg, brd, fg) = match sk.color_tier.as_str() {
                                            "rainbow" => (Color32::from_rgb(212, 240, 232), Color32::from_rgb(168, 85, 247), Color32::from_rgb(15, 23, 42)),
                                            "pink" => (Color32::from_rgb(251, 207, 232), Color32::from_rgb(219, 39, 119), Color32::from_rgb(80, 7, 36)),
                                            "gold" => (Color32::from_rgb(253, 224, 71), Color32::from_rgb(217, 119, 6), Color32::from_rgb(69, 26, 3)),
                                            _ => (Color32::from_rgb(226, 232, 240), Color32::from_rgb(148, 163, 184), Color32::from_rgb(15, 23, 42)),
                                        };
                                        let final_brd = if sel {
                                            p.accent_green
                                        } else if sk.is_dead {
                                            p.error_text
                                        } else {
                                            brd
                                        };
                                        let resp = egui::Frame::new()
                                            .fill(if sk.is_dead { Color32::from_rgb(254, 226, 226) } else { bg })
                                            .stroke(Stroke::new(if sk.is_dead || sel { 2.0_f32 } else { 1.0_f32 }, final_brd))
                                            .corner_radius(CornerRadius::same(7))
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(col_ui, |ui| {
                                                let aw = (ui.available_width() - 4.0).max(80.0);
                                                ui.set_width(aw);
                                                ui.set_max_width(aw);
                                                ui.horizontal(|ui| {
                                                    if let Some(tex) = self.img_cache.get(ImageKey::Skill(sk.icon_id), ctx) {
                                                        ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(20.0, 20.0)));
                                                    }
                                                    ui.add(egui::Label::new(RichText::new(&sk.name).strong().size(12.0).color(fg)).truncate());
                                                });
                                                let sub = if sk.is_dead {
                                                    format!("{} · {}%", sk.status_note, sk.reliability_pct)
                                                } else {
                                                    format!("~{} TT · {}% · {}", sk.expected_tt_pts, sk.reliability_pct, sk.skill_type_label)
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(sub)
                                                            .size(10.5)
                                                            .color(if sk.is_dead { Color32::from_rgb(153, 27, 27) } else { fg }),
                                                    )
                                                    .truncate(),
                                                );
                                            })
                                            .response;
                                        let click = col_ui
                                            .interact(resp.rect, col_ui.next_auto_id(), egui::Sense::click())
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        if click.clicked() {
                                            clicked_skill = Some((sk.skill_id, resp.rect));
                                        }
                                    }
                                });
                                ui.add_space(5.0);
                            }
                        });
                    });
            });

        if close_modal {
            self.modal_vet_key = None;
            self.vet_selected_skill_id = None;
            self.vet_selected_skill_anchor = None;
            return;
        }
        let just_clicked = clicked_skill.is_some();
        if let Some((sid, rect)) = clicked_skill {
            let same = self.vet_selected_skill_id == Some(sid)
                && self.vet_selected_skill_anchor.is_some_and(|a| (a.center() - rect.center()).length() < 4.0);
            if same {
                self.vet_selected_skill_id = None;
                self.vet_selected_skill_anchor = None;
            } else {
                self.vet_selected_skill_id = Some(sid);
                self.vet_selected_skill_anchor = Some(rect);
            }
        }
        if let (Some(sid), Some(anchor)) = (self.vet_selected_skill_id, self.vet_selected_skill_anchor) {
            if let Some(sk) = run.skill_details.iter().find(|s| s.skill_id == sid) {
                let pop_w = (screen.width() - 32.0).min(460.0).max(300.0);
                let pos_x = anchor.left().clamp(screen.left() + 14.0, (screen.right() - pop_w - 14.0).max(screen.left() + 14.0));
                let pos_y = if anchor.bottom() + 200.0 <= screen.bottom() - 12.0 {
                    anchor.bottom() + 6.0
                } else {
                    (anchor.top() - 210.0).max(screen.top() + 12.0)
                };
                let mut close_pop = false;
                let area_resp = egui::Area::new(egui::Id::new("vet_skill_popover"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(egui::pos2(pos_x, pos_y))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.popover_bg)
                            .stroke(Stroke::new(1.5_f32, if sk.is_dead { p.error_text } else { p.accent_green }))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                let iw = (pop_w - 24.0).max(260.0);
                                ui.set_width(iw);
                                row_split_right(
                                    ui,
                                    24.0,
                                    |ui| {
                                        if btn_secondary(ui, "✕").clicked() {
                                            close_pop = true;
                                        }
                                    },
                                    |ui| {
                                        ui.label(RichText::new(&sk.name).strong().size(14.0));
                                        color_pill(ui, &sk.skill_type_label, p.pill_blue_bg, p.pill_blue_fg);
                                        if sk.is_dead {
                                            color_pill(ui, &sk.status_note, p.danger_bg, p.error_text);
                                        }
                                    },
                                );
                                ui.add_space(4.0);
                                if !sk.human_description.is_empty() {
                                    ui.add(egui::Label::new(RichText::new(&sk.human_description).size(12.0)).wrap());
                                }
                                if !sk.description.is_empty() {
                                    ui.add_space(4.0);
                                    ui.add(egui::Label::new(RichText::new(&sk.description).size(11.5).color(p.text_muted)).wrap());
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("~{} TT pts · Proc {}%", sk.expected_tt_pts, sk.reliability_pct))
                                        .strong()
                                        .size(11.5)
                                        .color(if sk.is_dead { p.error_text } else { p.accent_green_text }),
                                );
                            });
                    });
                let pop_rect = area_resp.response.rect;
                let inside = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()).is_some_and(|pt| pop_rect.contains(pt)));
                if close_pop || (!just_clicked && ctx.input(|i| i.pointer.primary_clicked()) && !inside) {
                    self.vet_selected_skill_id = None;
                    self.vet_selected_skill_anchor = None;
                }
            }
        }
    }

    fn render_current_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::palette();
        let mut open_export = false;
        row_split_right(
            ui,
            34.0,
            |ui| {
                if btn_primary(ui, &i18n::t("export_log.btn"))
                    .on_hover_text(i18n::t("export_log.btn_tip"))
                    .clicked()
                {
                    open_export = true;
                }
            },
            |ui| {
                ui.label(RichText::new(i18n::t("current.title")).strong().size(16.0));
                ui.label(
                    RichText::new(i18n::t("current.subtitle"))
                        .size(12.0)
                        .color(p.text_muted),
                );
            },
        );
        if open_export {
            self.export_status_msg.clear();
            self.export_status_ok = None;
            self.show_export_log_modal = true;
        }
        ui.add_space(10.0);

        let mut open_vet: Option<(usize, usize)> = None;
        for (cat_idx, cat) in self.core.plan.current_team.categories.iter().enumerate() {
            card_box(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&cat.category_name_ru).strong().size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(i18n::tf("current.cat_sum", &[&fmt_num(cat.total_category_score)]))
                                .strong()
                                .color(p.accent_red_text),
                        );
                    });
                });
                ui.separator();
                ui.columns(cat.runners.len().max(1), |cols| {
                    for (idx, run) in cat.runners.iter().enumerate() {
                        let ui = &mut cols[idx];
                        let card_resp = egui::Frame::new()
                            .fill(p.subcard_bg)
                            .stroke(Stroke::new(1.0_f32, if run.is_ace { p.accent_red } else { p.border }))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                let card_w = ui.available_width();
                                let text_w = (card_w - 44.0 - 8.0).max(110.0);
                                ui.horizontal_top(|ui| {
                                    if let Some(tex) = self.img_cache.get(ImageKey::Chara(run.chara_id, run.card_id), ctx) {
                                        ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(42.0, 50.0)));
                                    } else {
                                        placeholder_box(ui, Vec2::new(42.0, 50.0));
                                    }
                                    ui.allocate_ui_with_layout(Vec2::new(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(&run.name).strong());
                                            if run.is_ace {
                                                color_pill(ui, "ACE", p.accent_red_pill_bg, p.accent_red_text);
                                            }
                                            render_style_pill(ui, run.style_id, &run.style_name);
                                            if run.dead_skill_count > 0 {
                                                color_pill(
                                                    ui,
                                                    &i18n::tf("vet.card.dead_badge", &[&run.dead_skill_count.to_string()]),
                                                    p.danger_bg,
                                                    p.error_text,
                                                );
                                            }
                                        });
                                    });
                                });
                                ui.add_space(4.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::tf(
                                            "current.runner_metrics",
                                            &[
                                                &run.rank_score.to_string(),
                                                &run.skill_count.to_string(),
                                                &run.score_breakdown.projected_wit_proc_pct.to_string(),
                                                &run.score_breakdown.expected_skill_procs.to_string(),
                                                &fmt_num(run.estimated_tt_score),
                                            ],
                                        ))
                                        .size(11.5),
                                    )
                                    .wrap(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "Spd {} · Sta {} · Pow {} · Gut {} · Wit {}",
                                            run.speed, run.stamina, run.power, run.guts, run.wiz
                                        ))
                                        .size(11.5)
                                        .color(p.text_secondary),
                                    )
                                    .wrap(),
                                );
                                let warn_suf = if run.warnings.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · ⚠ {}", run.warnings)
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(i18n::tf(
                                            "current.apt_line",
                                            &[&run.surface_apt, &run.distance_apt, &run.style_apt, &warn_suf],
                                        ))
                                        .size(11.5)
                                        .color(if run.warnings.is_empty() { p.text_muted } else { p.error_text }),
                                    )
                                    .wrap(),
                                );
                            });
                        let click = ui
                            .interact(card_resp.response.rect, ui.make_persistent_id(format!("vet_card_{}_{}", cat_idx, idx)), egui::Sense::click())
                            .on_hover_text(i18n::t("vet.card.click_tip"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if click.clicked() {
                            open_vet = Some((cat_idx, idx));
                        }
                    }
                });
            });
            ui.add_space(8.0);
        }
        if let Some((c, i)) = open_vet {
            self.modal_vet_key = Some((c, i));
            self.vet_selected_skill_id = None;
            self.vet_selected_skill_anchor = None;
            ctx.request_repaint();
        }

        let mut open_plan_slot: Option<String> = None;
        ui.add_space(12.0);
        ui.label(RichText::new(i18n::t("upgrade.title")).strong().size(15.5));
        ui.add_space(6.0);
        card_box(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("upgrade_scroll").show(ui, |ui| {
                egui::Grid::new("upgrade_grid")
                    .striped(true)
                    .max_col_width(360.0)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for h_key in [
                            "upgrade.col.rank",
                            "upgrade.col.cat",
                            "upgrade.col.current",
                            "upgrade.col.plan",
                            "upgrade.col.gain",
                            "upgrade.col.action",
                        ] {
                            ui.label(RichText::new(i18n::t(h_key)).strong().size(12.0).color(p.text_muted));
                        }
                        ui.label(RichText::new("").size(12.0));
                        ui.end_row();
                        for u in &self.core.plan.upgrade_priorities {
                            ui.label(u.priority_rank.to_string());
                            ui.label(&u.category_name);
                            ui.label(&u.current_name);
                            if btn_secondary(ui, &u.planned_name)
                                .on_hover_text(i18n::t("upgrade.btn_open"))
                                .clicked()
                            {
                                open_plan_slot = Some(u.slot_key.clone());
                            }
                            let col = if u.gain >= 0.0 { p.accent_green_text } else { p.error_text };
                            ui.label(RichText::new(format!("{}{}", if u.gain >= 0.0 { "+" } else { "" }, u.gain.round() as i32)).strong().color(col));
                            ui.add(egui::Label::new(RichText::new(&u.action_summary).size(12.0)).wrap());
                            if btn_primary(ui, &i18n::t("upgrade.btn_open")).clicked() {
                                open_plan_slot = Some(u.slot_key.clone());
                            }
                            ui.end_row();
                        }
                    });
            });
        });
        if let Some(sk) = open_plan_slot {
            self.open_runner_slot_modal(sk);
            ctx.request_repaint();
        }
    }

    fn render_friends_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::palette();
        let s = self.core.plan.friend_audit_summary.clone();
        ui.columns(5, |cols| {
            stat_card(&mut cols[0], &i18n::t("friends.kpi.following"), &s.total_following.to_string(), p.text_primary, None);
            stat_card(&mut cols[1], &i18n::t("friends.kpi.essential"), &s.keep_essential.to_string(), p.accent_green_text, None);
            stat_card(&mut cols[2], &i18n::t("friends.kpi.useful"), &s.keep_useful.to_string(), p.text_primary, None);
            stat_card(&mut cols[3], &i18n::t("friends.kpi.duplicate"), &s.duplicate_count.to_string(), p.accent_red_text, None);
            stat_card(&mut cols[4], &i18n::t("friends.kpi.outdated"), &s.outdated_count.to_string(), p.error_text, None);
        });

        ui.add_space(8.0);
        if self.core.account.following_friends.is_empty() {
            let mut do_dump_from_friends = false;
            egui::Frame::new()
                .fill(p.accent_red_soft_bg)
                .stroke(Stroke::new(1.0_f32, p.accent_red_soft_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.label(RichText::new(i18n::t("friends.empty_hint_title")).strong().size(13.0).color(p.accent_red_text));
                    ui.add_space(3.0);
                    ui.add(egui::Label::new(RichText::new(i18n::t("friends.empty_hint_body")).size(12.0).color(p.text_primary)).wrap());
                    ui.add_space(6.0);
                    if btn_primary(ui, &i18n::t("app.btn.dump")).clicked() {
                        do_dump_from_friends = true;
                    }
                });
            if do_dump_from_friends {
                self.active_tab = ActiveTab::Dump;
                if self.core.dumper.get_status().exe_found {
                    self.trigger_dump("once");
                }
            }
        } else {
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::t("friends.refresh_hint"))
                        .size(11.5)
                        .color(p.text_muted),
                )
                .wrap(),
            );
        }

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for (code, fkey, cnt) in [
                ("all", "friends.filter.all", s.total_following),
                ("outdated", "friends.filter.outdated", s.outdated_count),
                ("duplicate", "friends.filter.duplicate", s.duplicate_count),
                ("keep_useful", "friends.filter.useful", s.keep_useful),
                ("keep_essential", "friends.filter.essential", s.keep_essential),
            ] {
                let active = self.friend_filter == code;
                if tab_pill_btn(ui, &i18n::tf(fkey, &[&cnt.to_string()]), active).clicked() {
                    self.friend_filter = code.to_string();
                }
            }
            if btn_amber_enabled(ui, !self.enrich_running, &i18n::t("friends.btn.enrich")).clicked() {
                self.start_friend_enrichment();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.friend_search)
                    .desired_width(250.0)
                    .hint_text(i18n::t("friends.search_hint")),
            );
        });

        if self.enrich_running {
            ui.add_space(6.0);
            let frac = if self.enrich_total > 0 { (self.enrich_done as f32) / (self.enrich_total as f32) } else { 0.0 };
            let pct = (frac * 100.0).round() as i32;
            let mut right = format!("{}/{} ({}%)", self.enrich_done, self.enrich_total, pct);
            if let Some(eta) = format_eta(self.enrich_started_at, frac) {
                right.push_str(&format!(" · {}", eta));
            }
            render_progress_bar(ui, frac, &self.enrich_msg, &right, p.progress_fill);
        }

        ui.add_space(8.0);
        let q = self.friend_search.trim().to_lowercase();
        let mut copy_req: Option<String> = None;

        if !self.core.plan.multi_slot_rentals.is_empty() {
            card_box(ui, |ui| {
                ui.label(RichText::new(i18n::t("friends.multi_slot_title")).strong().size(14.0).color(p.accent_green_text));
                ui.label(RichText::new(i18n::t("friends.multi_slot_sub")).size(11.5).color(p.text_muted));
                ui.add_space(6.0);
                for ms in self.core.plan.multi_slot_rentals.iter().take(6) {
                    egui::Frame::new()
                        .fill(p.subcard_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&ms.trainer_name).strong().size(12.5));
                                color_pill(
                                    ui,
                                    &i18n::tf("friends.multi_slot_cnt", &[&ms.coverage_count.to_string()]),
                                    p.accent_green_pill_bg,
                                    p.accent_green_text,
                                );
                                if ms.is_following {
                                    color_pill(ui, &i18n::t("plan.runner.in_friends"), p.pill_blue_bg, p.pill_blue_fg);
                                }
                                if btn_copy_chip(ui, &format!("ID: {}", ms.account_id)).clicked() {
                                    copy_req = Some(ms.account_id.clone());
                                }
                                if !ms.support_card_name.is_empty() {
                                    ui.label(RichText::new(format!("Support: {} (LB{})", ms.support_card_name, ms.support_lb)).size(11.5).color(p.text_secondary));
                                }
                                if !ms.parent_name.is_empty() {
                                    ui.label(RichText::new(format!("Parent: {}", ms.parent_name)).size(11.5).color(p.text_secondary));
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for sl in &ms.covered_slots {
                                    color_pill(ui, sl, p.pill_neutral_bg, p.pill_neutral_fg);
                                }
                            });
                        });
                    ui.add_space(4.0);
                }
            });
            ui.add_space(8.0);
        }

        card_box(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("friends_scroll").show(ui, |ui| {
                egui::Grid::new("friends_grid")
                    .striped(true)
                    .max_col_width(300.0)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        for h_key in [
                            "friends.col.trainer",
                            "friends.col.support",
                            "friends.col.legacy",
                            "friends.col.utility",
                            "friends.col.verdict",
                        ] {
                            ui.label(RichText::new(i18n::t(h_key)).strong().size(12.0).color(p.text_muted));
                        }
                        ui.end_row();
                        for f in &self.core.plan.friend_audit {
                            if self.friend_filter != "all" && f.verdict != self.friend_filter {
                                continue;
                            }
                            if !q.is_empty() {
                                let hay = format!(
                                    "{} {} {} {} {} {} {}",
                                    f.name,
                                    f.viewer_id,
                                    f.support_card_name,
                                    f.parent_name,
                                    f.parent_blue_tags.join(" "),
                                    f.parent_pink_tags.join(" "),
                                    f.verdict_reason
                                )
                                .to_lowercase();
                                if !hay.contains(&q) {
                                    continue;
                                }
                            }

                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&f.name).strong());
                                    color_pill(
                                        ui,
                                        &f.friend_state_label,
                                        if f.friend_state == 3 { p.accent_green_pill_bg } else { p.pill_neutral_bg },
                                        if f.friend_state == 3 { p.accent_green_text } else { p.pill_neutral_fg },
                                    );
                                });
                                if btn_copy_chip(ui, &format!("ID: {}", f.viewer_id)).clicked() {
                                    copy_req = Some(f.viewer_id.to_string());
                                }
                                ui.label(
                                    RichText::new(i18n::tf(
                                        "friends.last_login",
                                        &[&f.last_login_time, &f.days_since_login.to_string()],
                                    ))
                                    .size(11.0)
                                    .color(p.text_muted),
                                );
                            });

                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&f.support_card_name).strong().size(12.0));
                                    color_pill(ui, &format!("{} LB{}", f.support_rarity, f.support_lb), p.pill_neutral_bg, p.pill_neutral_fg);
                                });
                                ui.add(egui::Label::new(RichText::new(&f.support_note).size(11.5).color(p.text_muted)).wrap());
                            });

                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&f.parent_name).strong().size(12.0));
                                    if f.is_enriched {
                                        color_pill(ui, &i18n::t("friends.full_lineage"), p.accent_green_pill_bg, p.accent_green_text);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for t in &f.parent_blue_tags {
                                        color_pill(ui, t, p.pill_blue_bg, p.pill_blue_fg);
                                    }
                                    for t in &f.parent_pink_tags {
                                        color_pill(ui, t, p.pill_pink_bg, p.pill_pink_fg);
                                    }
                                    color_pill(ui, &format!("White: {}", f.parent_white_count), p.pill_neutral_bg, p.pill_neutral_fg);
                                });
                                ui.add(egui::Label::new(RichText::new(&f.parent_note).size(11.5).color(p.text_muted)).wrap());
                            });

                            ui.vertical(|ui| {
                                if f.used_in_slots.is_empty() {
                                    ui.label(RichText::new(i18n::t("friends.not_used")).size(11.5).color(p.text_muted));
                                } else {
                                    for sl in &f.used_in_slots {
                                        ui.label(RichText::new(format!("• {}", sl)).size(11.5).color(p.accent_green_text));
                                    }
                                }
                            });

                            ui.vertical(|ui| {
                                let (vbg, vfg) = match f.verdict.as_str() {
                                    "outdated" => (p.danger_bg, p.error_text),
                                    "duplicate" => (p.accent_red_pill_bg, p.accent_red_text),
                                    "keep_essential" => (p.accent_green_pill_bg, p.accent_green_text),
                                    _ => (p.pill_blue_bg, p.pill_blue_fg),
                                };
                                color_pill(ui, &f.verdict_label_ru, vbg, vfg);
                                ui.add(egui::Label::new(RichText::new(&f.verdict_reason).size(11.5).color(p.text_muted)).wrap());
                            });
                            ui.end_row();
                        }
                    });
            });
        });

        if let Some(vid) = copy_req {
            self.copy_with_toast(ctx, &vid, "Trainer ID");
        }
    }

    fn render_account_tab(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette();
        ui.horizontal_wrapped(|ui| {
            if tab_pill_btn(
                ui,
                &i18n::tf("account.subtab.cards", &[&self.core.account.owned_cards.len().to_string()]),
                self.acc_subtab == AccountSubTab::Cards,
            )
            .clicked()
            {
                self.acc_subtab = AccountSubTab::Cards;
            }
            if tab_pill_btn(
                ui,
                &i18n::tf("account.subtab.supports", &[&self.core.account.owned_supports.len().to_string()]),
                self.acc_subtab == AccountSubTab::Supports,
            )
            .clicked()
            {
                self.acc_subtab = AccountSubTab::Supports;
            }
            if tab_pill_btn(
                ui,
                &i18n::tf("account.subtab.veterans", &[&self.core.account.veterans.len().to_string()]),
                self.acc_subtab == AccountSubTab::Veterans,
            )
            .clicked()
            {
                self.acc_subtab = AccountSubTab::Veterans;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.acc_search)
                    .desired_width(250.0)
                    .hint_text(i18n::t("account.search_hint")),
            );
        });
        ui.add_space(8.0);
        let q = self.acc_search.trim().to_lowercase();

        card_box(ui, |ui| match self.acc_subtab {
            AccountSubTab::Cards => {
                egui::ScrollArea::horizontal().id_salt("acc_cards_scroll").show(ui, |ui| {
                    egui::Grid::new("acc_cards_grid").striped(true).spacing([12.0, 5.0]).show(ui, |ui| {
                        for h in [
                            i18n::t("account.cards.col.chara"),
                            "★".to_string(),
                            i18n::t("account.cards.col.pot"),
                            "Turf".into(), "Dirt".into(), "Short".into(), "Mile".into(), "Med".into(), "Long".into(),
                            "Front".into(), "Pace".into(), "Late".into(), "End".into(),
                        ] {
                            ui.label(RichText::new(h).strong().size(12.0).color(p.text_muted));
                        }
                        ui.end_row();
                        for c in &self.core.account.owned_cards {
                            if !q.is_empty() && !c.name.to_lowercase().contains(&q) {
                                continue;
                            }
                            ui.label(RichText::new(&c.name).strong());
                            ui.label(format!("{}★", c.rarity));
                            ui.label(format!("Lv{}", c.talent_level));
                            if let Some(m) = &c.master {
                                for rank in [
                                    m.proper_turf, m.proper_dirt, m.proper_short, m.proper_mile, m.proper_medium, m.proper_long,
                                    m.proper_front, m.proper_pace, m.proper_late, m.proper_end,
                                ] {
                                    let l = aptitude_letter(rank);
                                    ui.label(RichText::new(l).strong().color(p.apt_color(l)));
                                }
                            } else {
                                for _ in 0..10 {
                                    ui.label("?");
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
            }
            AccountSubTab::Supports => {
                egui::ScrollArea::horizontal().id_salt("acc_sups_scroll").show(ui, |ui| {
                    egui::Grid::new("acc_sups_grid").striped(true).spacing([12.0, 5.0]).show(ui, |ui| {
                        for h_key in [
                            "account.sups.col.name",
                            "account.sups.col.type",
                            "account.sups.col.rarity",
                            "account.sups.col.lb",
                            "account.sups.col.lv",
                            "account.sups.col.score",
                            "account.sups.col.friend",
                            "account.sups.col.te",
                            "account.sups.col.spec",
                            "account.sups.col.race",
                        ] {
                            ui.label(RichText::new(i18n::t(h_key)).strong().size(12.0).color(p.text_muted));
                        }
                        ui.end_row();
                        for s in &self.core.account.owned_supports {
                            if !q.is_empty()
                                && !s.master.full_name.to_lowercase().contains(&q)
                                && !s.master.type_name().to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            ui.label(RichText::new(&s.master.full_name).strong());
                            ui.label(s.master.type_name());
                            ui.label(rarity_label(s.master.rarity));
                            ui.label(format!("LB{}", s.limit_break));
                            ui.label(format!("{}/{}", s.level, s.max_level));
                            ui.label(RichText::new(format!("{}", s.general_score)).strong());
                            ui.label(format!("{}%", s.stats.friendship_bonus as i32));
                            ui.label(format!("{}%", s.stats.training_eff as i32));
                            ui.label(format!("{}", s.stats.specialty_priority as i32));
                            ui.label(format!("{}%", s.stats.race_bonus as i32));
                            ui.end_row();
                        }
                    });
                });
            }
            AccountSubTab::Veterans => {
                egui::ScrollArea::horizontal().id_salt("acc_vets_scroll").show(ui, |ui| {
                    egui::Grid::new("acc_vets_grid").striped(true).spacing([12.0, 5.0]).show(ui, |ui| {
                        for h_key in [
                            "account.vets.col.name",
                            "account.vets.col.score",
                            "account.vets.col.stats",
                            "account.vets.col.blue",
                            "account.vets.col.pink",
                            "account.vets.col.white",
                        ] {
                            ui.label(RichText::new(i18n::t(h_key)).strong().size(12.0).color(p.text_muted));
                        }
                        ui.end_row();
                        for v in &self.core.account.veterans {
                            if !q.is_empty()
                                && !v.name.to_lowercase().contains(&q)
                                && !v.lineage_blue_stars.keys().any(|k| k.to_lowercase().contains(&q))
                                && !v.lineage_pink_stars.keys().any(|k| k.to_lowercase().contains(&q))
                            {
                                continue;
                            }
                            ui.label(RichText::new(&v.name).strong());
                            ui.label(v.rank_score.to_string());
                            ui.label(format!("{}/{}/{}/{}/{}", v.speed, v.stamina, v.power, v.guts, v.wiz));
                            ui.horizontal_wrapped(|ui| {
                                for (k, val) in &v.lineage_blue_stars {
                                    color_pill(ui, &format!("{} {}★", k, val), p.pill_blue_bg, p.pill_blue_fg);
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for (k, val) in &v.lineage_pink_stars {
                                    color_pill(ui, &format!("{} {}★", k, val), p.pill_pink_bg, p.pill_pink_fg);
                                }
                            });
                            ui.label(format!("{}★", v.white_stars_total));
                            ui.end_row();
                        }
                    });
                });
            }
        });
    }

    fn render_dump_tab(&mut self, ui: &mut egui::Ui, ds: &DumpStatusDto) {
        let p = theme::palette();
        ui.columns(2, |cols| {
            card_box(&mut cols[0], |ui| {
                ui.label(RichText::new(i18n::t("dump.title")).strong().size(16.0));
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t("dump.desc"))
                            .size(12.0)
                            .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t("dump.friends_hint"))
                            .size(11.5)
                            .color(p.accent_green_text),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                let missing_str = i18n::t("dump.missing");
                ui.add(
                    egui::Label::new(format!(
                        "umadump.exe: {}",
                        if ds.exe_found { &ds.exe_path } else { &missing_str }
                    ))
                    .wrap(),
                );
                ui.add(egui::Label::new(i18n::tf("dump.output_dir", &[&ds.output_dir])).wrap());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if btn_primary_enabled(ui, !ds.is_running && ds.exe_found, &i18n::t("dump.btn.once")).clicked() {
                        self.trigger_dump("once");
                    }
                    if btn_amber_enabled(ui, !ds.is_running && ds.exe_found, &i18n::t("dump.btn.daemon")).clicked() {
                        self.trigger_dump("daemon");
                    }
                    if btn_danger_enabled(ui, ds.is_running, &i18n::t("dump.btn.stop")).clicked() {
                        self.dump_status_cache = None;
                        match self.core.dumper.stop() {
                            Ok(m) | Err(m) => self.show_toast(m),
                        }
                    }
                });
                ui.add_space(6.0);
                ui.checkbox(&mut self.dump_verbose, i18n::t("dump.verbose"));
                ui.horizontal(|ui| {
                    ui.label(i18n::t("dump.metadata_label"));
                    ui.add(egui::TextEdit::singleline(&mut self.dump_meta_path).desired_width(ui.available_width()));
                });
                ui.add_space(10.0);
                let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
                egui::Frame::new()
                    .fill(if hovering { p.drop_hover_bg } else { p.drop_idle_bg })
                    .stroke(Stroke::new(
                        if hovering { 2.0_f32 } else { 1.0_f32 },
                        if hovering || !ds.exe_found {
                            p.accent_green
                        } else {
                            p.drop_idle_border
                        },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        let mut pick_req = false;
                        let msg = if hovering {
                            i18n::t("dump.drop_release")
                        } else if ds.exe_found {
                            i18n::t("dump.drop_update")
                        } else {
                            i18n::t("dump.drop_install")
                        };
                        row_split_right(
                            ui,
                            28.0,
                            |ui| {
                                if btn_secondary(ui, &i18n::t("dump.btn.browse")).clicked() {
                                    pick_req = true;
                                }
                            },
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(msg).size(12.0).color(if hovering {
                                            p.accent_green_text
                                        } else {
                                            p.text_muted
                                        }),
                                    )
                                    .wrap(),
                                );
                            },
                        );
                        if pick_req {
                            if let Some(pf) = pick_exe_file_dialog() {
                                match self.install_umadump_exe(&pf) {
                                    Ok(m) => self.show_toast(m),
                                    Err(e) => self.show_toast(e),
                                }
                            }
                        }
                    });
                ui.add_space(10.0);
                ui.label(RichText::new(i18n::t("dump.files_title")).strong());
                egui::Grid::new("dump_files_grid").striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for (fname, ts) in &ds.file_timestamps {
                        ui.monospace(fname);
                        ui.label(ts);
                        ui.end_row();
                    }
                });
            });

            card_box(&mut cols[1], |ui| {
                let txt = if ds.is_running {
                    i18n::tf("dump.status.running", &[&ds.mode])
                } else {
                    i18n::tf("dump.status.ready", &[&ds.exit_code.to_string()])
                };
                row_split_right(
                    ui,
                    26.0,
                    |ui| {
                        status_pill(ui, &txt, !ds.is_running);
                    },
                    |ui| {
                        ui.label(RichText::new(i18n::t("dump.log_title")).strong().size(16.0));
                    },
                );
                ui.separator();
                egui::Frame::new()
                    .fill(p.log_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .max_height(430.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let log_str = ds.logs.join("\n");
                                let empty_log = i18n::t("dump.log_empty");
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(if log_str.is_empty() { &empty_log } else { &log_str })
                                            .monospace()
                                            .size(11.5)
                                            .color(p.log_text),
                                    )
                                    .wrap(),
                                );
                            });
                    });
            });
        });
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette();
        let mut restore_chara: Option<i32> = None;
        let mut test_key = false;
        let mut save_cfg = false;
        let mut lang_change: Option<String> = None;
        let mut theme_change: Option<ThemeMode> = None;
        let ctx_clone = ui.ctx().clone();

        ui.columns(2, |cols| {
            card_box(&mut cols[0], |ui| {
                ui.label(RichText::new(i18n::t("settings.umamoe_title")).strong().size(15.5));
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t("settings.umamoe_desc"))
                            .size(12.0)
                            .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                ui.label("uma.moe X-API-Key:");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.cfg_apikey).password(true).desired_width(340.0));
                    if btn_secondary(ui, &i18n::t("settings.btn.test_key")).clicked() {
                        test_key = true;
                    }
                });
                if !self.key_test_msg.is_empty() {
                    let col = match self.key_test_ok {
                        Some(true) => p.accent_green_text,
                        Some(false) => p.error_text,
                        None => p.text_primary,
                    };
                    ui.add(egui::Label::new(RichText::new(&self.key_test_msg).color(col).size(12.0)).wrap());
                }

                ui.add_space(14.0);
                ui.label(RichText::new(i18n::t("settings.paths_title")).strong().size(15.5));
                ui.add_space(4.0);
                ui.label(i18n::t("settings.master_path"));
                ui.add(egui::TextEdit::singleline(&mut self.cfg_master).desired_width(ui.available_width()));
                if !self.core.master.master_path.is_empty() {
                    let active_txt = i18n::tf(
                        "settings.master_active",
                        &[
                            &self.core.master.master_path,
                            &self.core.master.scenarios.len().to_string(),
                        ],
                    );
                    ui.add(egui::Label::new(RichText::new(active_txt).size(11.0).color(p.text_muted)).wrap());
                }
                ui.add_space(4.0);
                ui.label(i18n::t("settings.umadump_dir"));
                ui.add(egui::TextEdit::singleline(&mut self.cfg_umadump_dir).desired_width(ui.available_width()));
                ui.add_space(4.0);
                ui.label(i18n::t("settings.umadump_exe"));
                ui.add(egui::TextEdit::singleline(&mut self.cfg_umadump_exe).desired_width(ui.available_width()));
            });

            card_box(&mut cols[1], |ui| {
                ui.label(RichText::new(i18n::t("settings.lang_title")).strong().size(15.5));
                ui.add_space(4.0);
                if let Some(code) = render_lang_selector_full(ui, "settings_lang_combo", 220.0) {
                    lang_change = Some(code);
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::t("settings.lang_hint"))
                            .size(11.5)
                            .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(10.0);
                ui.label(RichText::new(i18n::t("settings.theme_title")).strong().size(15.5));
                ui.add_space(4.0);
                let cur_theme = theme::current_mode();
                ui.horizontal_wrapped(|ui| {
                    if tab_pill_btn(ui, &i18n::t("theme.dark"), cur_theme == ThemeMode::Dark).clicked() {
                        theme_change = Some(ThemeMode::Dark);
                    }
                    if tab_pill_btn(ui, &i18n::t("theme.light"), cur_theme == ThemeMode::Light).clicked() {
                        theme_change = Some(ThemeMode::Light);
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new(i18n::t("settings.opt_title")).strong().size(15.5));
                ui.add_space(6.0);
                ui.checkbox(&mut self.cfg_allow_apt, i18n::t("settings.allow_apt"));
                ui.checkbox(&mut self.cfg_diversity, i18n::t("settings.diversity"));
                ui.add_space(8.0);
                ui.label(i18n::t("settings.scenario_mode"));
                let mut scen_opts: Vec<(String, String)> = vec![(
                    "auto".to_string(),
                    i18n::t("settings.scenario_auto"),
                )];
                let mut avail_scens: Vec<&MasterScenario> = self.core.master.scenarios.values().collect();
                avail_scens.sort_by(|a, b| b.sort_id.cmp(&a.sort_id).then_with(|| b.scenario_id.cmp(&a.scenario_id)));
                for sc in avail_scens {
                    let s_lbl = scenario_label(sc.scenario_id, &sc.short_name);
                    scen_opts.push((
                        sc.scenario_id.to_string(),
                        i18n::tf("settings.scenario_only", &[s_lbl]),
                    ));
                }
                let cur_lbl = scen_opts
                    .iter()
                    .find(|(v, _)| v == &self.cfg_scenario_mode)
                    .map(|(_, l)| l.as_str())
                    .unwrap_or(scen_opts[0].1.as_str())
                    .to_string();
                egui::ComboBox::from_id_salt("cfg_scen_combo")
                    .selected_text(cur_lbl)
                    .truncate()
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for (val, lbl) in &scen_opts {
                            ui.selectable_value(&mut self.cfg_scenario_mode, val.clone(), lbl);
                        }
                    });

                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    if btn_primary(ui, &i18n::t("settings.btn.save")).clicked() {
                        save_cfg = true;
                    }
                    if btn_secondary(ui, &i18n::t("settings.btn.wizard")).clicked() {
                        self.show_setup_wizard = true;
                    }
                    if !self.cfg_save_msg.is_empty() {
                        ui.label(RichText::new(&self.cfg_save_msg).color(p.accent_green_text));
                    }
                });

                ui.add_space(16.0);
                ui.label(RichText::new(i18n::t("settings.excluded_title")).strong().size(15.0));
                if self.core.config.excluded_chara_ids.is_empty() {
                    ui.label(RichText::new(i18n::t("settings.excluded_none")).color(p.text_muted));
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for &cid in &self.core.config.excluded_chara_ids {
                            let cname = self.core.master.get_chara_name(cid);
                            if btn_secondary(ui, &i18n::tf("settings.excluded_restore", &[&cname, &cid.to_string()])).clicked() {
                                restore_chara = Some(cid);
                            }
                        }
                    });
                }
            });
        });

        if let Some(code) = lang_change {
            self.switch_language(&ctx_clone, &code);
        }
        if let Some(mode) = theme_change {
            if mode != theme::current_mode() {
                self.switch_theme(&ctx_clone, mode);
            }
        }
        if test_key {
            let k = self.cfg_apikey.clone();
            self.start_key_test(&k);
        }
        if save_cfg {
            let paths_changed = self.core.config.master_db_path != self.cfg_master.trim()
                || self.core.config.umadump_dir != self.cfg_umadump_dir.trim()
                || self.core.config.umadump_exe_path != self.cfg_umadump_exe.trim();
            self.core.config.uma_moe_api_key = self.cfg_apikey.trim().to_string();
            self.core.config.master_db_path = self.cfg_master.trim().to_string();
            self.core.config.umadump_dir = self.cfg_umadump_dir.trim().to_string();
            self.core.config.umadump_exe_path = self.cfg_umadump_exe.trim().to_string();
            self.core.config.allow_aptitude_upgrade = self.cfg_allow_apt;
            self.core.config.prefer_style_diversity = self.cfg_diversity;
            self.core.config.scenario_mode = self.cfg_scenario_mode.clone();
            self.core.save_config();
            self.reload_data_async(paths_changed);
            self.cfg_save_msg = i18n::t("settings.saved_inline");
            self.show_toast(i18n::t("toast.settings_saved"));
        }
        if let Some(cid) = restore_chara {
            self.core.config.excluded_chara_ids.retain(|&x| x != cid);
            self.core.save_config();
            self.start_plan_recalc();
        }
    }

    fn find_runner(&self, slot_key: &str) -> Option<&RunnerPlan> {
        for cp in &self.core.plan.categories {
            for r in &cp.runners {
                if r.slot_key == slot_key {
                    return Some(r);
                }
            }
        }
        None
    }

    fn render_setup_wizard(&mut self, ctx: &egui::Context) {
        let p = theme::palette();
        let mut close_save = false;
        let mut close_skip = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut do_test_key = false;
        let mut do_pick_file = false;

        let (is_hovering_file, dropped_files) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if let Some(dropped_path) = dropped_files.into_iter().find_map(|d| d.path) {
            match self.install_umadump_exe(&dropped_path) {
                Ok(msg) => {
                    self.setup_status_ok = Some(true);
                    self.setup_status_msg = msg.clone();
                    self.show_toast(msg);
                }
                Err(err) => {
                    self.setup_status_ok = Some(false);
                    self.setup_status_msg = err.clone();
                    self.show_toast(err);
                }
            }
        }

        let screen = ctx.screen_rect();
        let wiz_w = (screen.width() - 40.0).min(680.0).max(380.0);
        let wiz_h = (screen.height() - 40.0).min(610.0).max(360.0);

        egui::Area::new(egui::Id::new("setup_wizard_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, CornerRadius::ZERO, p.backdrop);
                if resp.clicked() {
                    close_skip = true;
                }
            });

        let dumper_installed = self.current_dump_status().exe_found;
        let exe_path_preview = self.cfg_umadump_exe.clone();

        egui::Window::new("setup_wizard_modal")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_size(Vec2::new(wiz_w, wiz_h))
            .max_size(Vec2::new(wiz_w, wiz_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(p.modal_bg)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                let inner_w = (wiz_w - 36.0).max(340.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                let mut wiz_lang: Option<String> = None;
                let mut wiz_theme: Option<ThemeMode> = None;
                row_split_right(
                    ui,
                    28.0,
                    |ui| {
                        if btn_secondary(ui, "✕").clicked() {
                            close_skip = true;
                        }
                        if let Some(code) = render_lang_selector(ui, "wizard_lang_btn") {
                            wiz_lang = Some(code);
                        }
                        if let Some(mode) = render_theme_toggle_btn(ui) {
                            wiz_theme = Some(mode);
                        }
                    },
                    |ui| {
                        ui.label(RichText::new(i18n::t("wizard.title")).strong().size(18.0).color(p.text_primary));
                    },
                );
                if let Some(code) = wiz_lang {
                    self.switch_language(ctx, &code);
                }
                if let Some(mode) = wiz_theme {
                    self.switch_theme(ctx, mode);
                }
                ui.label(
                    RichText::new(i18n::t("wizard.subtitle"))
                        .size(12.0)
                        .color(p.text_muted),
                );
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("setup_wizard_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // BLOCK 1: umadump.exe link + Drag & Drop installer
                        card_box(ui, |ui| {
                            row_split_right(
                                ui,
                                24.0,
                                |ui| {
                                    status_pill(
                                        ui,
                                        &if dumper_installed {
                                            i18n::t("wizard.installed")
                                        } else {
                                            i18n::t("wizard.required")
                                        },
                                        dumper_installed,
                                    );
                                },
                                |ui| {
                                    ui.label(RichText::new(i18n::t("wizard.step1_title")).strong().size(15.0).color(p.text_primary));
                                },
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(i18n::t("wizard.step1_desc"))
                                        .size(12.0)
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if btn_secondary(ui, &i18n::t("wizard.step1_github")).clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab("https://github.com/werseter/umadump/releases"));
                                }
                                ui.label(
                                    RichText::new("https://github.com/werseter/umadump")
                                        .monospace()
                                        .size(11.0)
                                        .color(p.link_text),
                                );
                            });
                            ui.add_space(8.0);

                            let drop_bg = if is_hovering_file {
                                p.drop_hover_bg
                            } else if dumper_installed {
                                p.drop_ok_bg
                            } else {
                                p.drop_idle_bg
                            };
                            let drop_brd = if is_hovering_file {
                                Stroke::new(2.0_f32, p.accent_green_hover)
                            } else if dumper_installed {
                                Stroke::new(1.5_f32, p.accent_green)
                            } else {
                                Stroke::new(1.5_f32, p.drop_idle_border)
                            };

                            egui::Frame::new()
                                .fill(drop_bg)
                                .stroke(drop_brd)
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(14, 14))
                                .show(ui, |ui| {
                                    ui.set_min_width((ui.available_width() - 28.0).max(200.0));
                                    ui.vertical_centered(|ui| {
                                        if is_hovering_file {
                                            ui.label(
                                                RichText::new(i18n::t("wizard.step1_drop_release"))
                                                    .strong()
                                                    .size(13.5)
                                                    .color(p.accent_green_text),
                                            );
                                        } else if dumper_installed {
                                            ui.label(
                                                RichText::new(i18n::t("wizard.step1_ready"))
                                                    .strong()
                                                    .size(13.5)
                                                    .color(p.accent_green_text),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(exe_path_preview)
                                                        .size(11.0)
                                                        .color(p.text_muted),
                                                )
                                                .wrap(),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new(i18n::t("wizard.step1_drop_here"))
                                                    .strong()
                                                    .size(14.0)
                                                    .color(p.text_primary),
                                            );
                                            ui.label(
                                                RichText::new(i18n::t("wizard.step1_browse_hint"))
                                                    .size(11.5)
                                                    .color(p.text_muted),
                                            );
                                        }
                                        ui.add_space(6.0);
                                        if btn_primary(ui, &i18n::t("wizard.step1_browse_btn")).clicked() {
                                            do_pick_file = true;
                                        }
                                    });
                                });

                            if !self.setup_status_msg.is_empty() {
                                ui.add_space(4.0);
                                let col = match self.setup_status_ok {
                                    Some(true) => p.accent_green_text,
                                    Some(false) => p.error_text,
                                    None => p.text_primary,
                                };
                                ui.add(egui::Label::new(RichText::new(&self.setup_status_msg).size(12.0).color(col)).wrap());
                            }
                        });

                        ui.add_space(10.0);

                        // BLOCK 2: uma.moe API Key
                        card_box(ui, |ui| {
                            let has_key = !self.cfg_apikey.trim().is_empty();
                            row_split_right(
                                ui,
                                24.0,
                                |ui| {
                                    status_pill(
                                        ui,
                                        &if has_key {
                                            i18n::t("wizard.key_entered")
                                        } else {
                                            i18n::t("wizard.optional")
                                        },
                                        has_key,
                                    );
                                },
                                |ui| {
                                    ui.label(RichText::new(i18n::t("wizard.step2_title")).strong().size(15.0).color(p.text_primary));
                                },
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(i18n::t("wizard.step2_desc"))
                                        .size(12.0)
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if btn_secondary(ui, &i18n::t("wizard.step2_open")).clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab("https://uma.moe/"));
                                }
                                ui.label(
                                    RichText::new("https://uma.moe/")
                                        .monospace()
                                        .size(11.0)
                                        .color(p.link_text_alt),
                                );
                            });
                            ui.add_space(8.0);
                            ui.label(RichText::new("uma.moe X-API-Key:").size(12.0).color(p.text_secondary));
                            ui.horizontal(|ui| {
                                let input_w = (ui.available_width() - 175.0).max(160.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.cfg_apikey)
                                        .password(!self.setup_show_key)
                                        .desired_width(input_w)
                                        .hint_text(i18n::t("wizard.step2_hint")),
                                );
                                let vis_lbl = if self.setup_show_key {
                                    i18n::t("wizard.hide")
                                } else {
                                    i18n::t("wizard.show")
                                };
                                if btn_secondary(ui, &vis_lbl).clicked() {
                                    self.setup_show_key = !self.setup_show_key;
                                }
                                if btn_secondary(ui, &i18n::t("wizard.check")).clicked() {
                                    do_test_key = true;
                                }
                            });
                            if !self.key_test_msg.is_empty() {
                                ui.add_space(4.0);
                                let col = match self.key_test_ok {
                                    Some(true) => p.accent_green_text,
                                    Some(false) => p.error_text,
                                    None => p.text_primary,
                                };
                                ui.add(egui::Label::new(RichText::new(&self.key_test_msg).size(12.0).color(col)).wrap());
                            }
                        });

                        ui.add_space(12.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if btn_primary(ui, &i18n::t("wizard.save_start")).clicked() {
                                    close_save = true;
                                }
                                if btn_secondary(ui, &i18n::t("wizard.later")).clicked() {
                                    close_skip = true;
                                }
                            },
                        );
                    });
            });

        if do_pick_file {
            if let Some(p) = pick_exe_file_dialog() {
                match self.install_umadump_exe(&p) {
                    Ok(msg) => {
                        self.setup_status_ok = Some(true);
                        self.setup_status_msg = msg.clone();
                        self.show_toast(msg);
                    }
                    Err(err) => {
                        self.setup_status_ok = Some(false);
                        self.setup_status_msg = err.clone();
                        self.show_toast(err);
                    }
                }
            }
        }
        if do_test_key {
            let k = self.cfg_apikey.clone();
            self.start_key_test(&k);
        }
        if close_save {
            self.core.config.uma_moe_api_key = self.cfg_apikey.trim().to_string();
            self.core.config.onboarding_completed = true;
            self.core.save_config();
            self.sync_config_fields();
            self.show_setup_wizard = false;
            self.show_toast(i18n::t("toast.settings_saved"));
        } else if close_skip {
            self.core.config.onboarding_completed = true;
            self.core.save_config();
            self.show_setup_wizard = false;
        }
    }

    fn build_calibration_json_string(&self) -> Result<String, String> {
        let feedback = CalibrationFeedback {
            tt_class: self.export_tt_class.clamp(1, 6),
            opponent_difficulty: self.export_difficulty.clone(),
            uses_parfait: self.export_parfait.clone(),
            raw_score_low: self.export_score_low.trim().to_string(),
            raw_score_avg: self.export_score_avg.trim().to_string(),
            raw_score_high: self.export_score_high.trim().to_string(),
            actual_score_low: parse_score_input(&self.export_score_low),
            actual_score_avg: parse_score_input(&self.export_score_avg),
            actual_score_high: parse_score_input(&self.export_score_high),
            notes: self.export_notes.trim().to_string(),
        };
        let report = build_calibration_report(&self.core.master, &self.core.account, &self.core.plan, &feedback);
        serialize_calibration_report(&report)
    }

    fn save_calibration_log_to_path(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match self.build_calibration_json_string().and_then(|json| {
            fs::write(path, json).map_err(|e| e.to_string())
        }) {
            Ok(()) => {
                let p_str = path.to_string_lossy().into_owned();
                let msg = i18n::tf("export_log.saved_ok", &[&p_str]);
                self.export_last_saved_path = Some(path.to_path_buf());
                self.export_status_ok = Some(true);
                self.export_status_msg = msg.clone();
                self.show_toast(msg);
            }
            Err(err) => {
                let msg = i18n::tf("export_log.saved_err", &[&err]);
                self.export_status_ok = Some(false);
                self.export_status_msg = msg.clone();
                self.show_toast(msg);
            }
        }
    }

    fn render_export_log_modal(&mut self, ctx: &egui::Context) {
        let p = theme::palette();
        let mut close_modal = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut do_save_as = false;
        let mut do_quick_save = false;
        let mut do_copy_json = false;
        let mut do_open_folder = false;

        let screen = ctx.screen_rect();
        let mod_w = (screen.width() - 40.0).min(640.0).max(380.0);
        let mod_h = (screen.height() - 40.0).min(585.0).max(360.0);

        egui::Area::new(egui::Id::new("export_log_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(rect, CornerRadius::ZERO, p.backdrop);
                if resp.clicked() {
                    close_modal = true;
                }
            });

        egui::Window::new("export_log_modal")
            .order(egui::Order::Foreground)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .movable(false)
            .fixed_size(Vec2::new(mod_w, mod_h))
            .max_size(Vec2::new(mod_w, mod_h))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::new()
                    .fill(p.modal_bg)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                let inner_w = (mod_w - 36.0).max(340.0);
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                row_split_right(
                    ui,
                    28.0,
                    |ui| {
                        if btn_secondary(ui, "✕").clicked() {
                            close_modal = true;
                        }
                    },
                    |ui| {
                        ui.label(RichText::new(i18n::t("export_log.title")).strong().size(17.5).color(p.text_primary));
                    },
                );
                ui.add(
                    egui::Label::new(RichText::new(i18n::t("export_log.subtitle")).size(12.0).color(p.text_muted)).wrap(),
                );
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("export_log_scroll")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.core.account.is_loaded {
                            egui::Frame::new()
                                .fill(p.danger_bg)
                                .stroke(Stroke::new(1.0_f32, p.error_text))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(i18n::t("export_log.no_data_warn")).size(12.0).color(p.error_text)).wrap());
                                });
                            ui.add_space(8.0);
                        } else {
                            let preview = i18n::tf(
                                "export_log.model_preview",
                                &[
                                    &self.core.plan.current_team_rank,
                                    &fmt_num(self.core.plan.current_team_rating as f64),
                                    &format!("{:.2}", self.core.plan.support_bonus_pct),
                                    &fmt_num(self.core.plan.current_avg_tt_score),
                                    &fmt_num(self.core.plan.current_team_tt_score),
                                ],
                            );
                            egui::Frame::new()
                                .fill(p.accent_green_soft_bg)
                                .stroke(Stroke::new(1.0_f32, p.accent_green_soft_border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(preview).strong().size(12.0).color(p.accent_green_text)).wrap());
                                });
                            ui.add_space(8.0);
                        }

                        // Card 1: Real Team Trials scores (Low / Avg / High)
                        card_box(ui, |ui| {
                            ui.label(RichText::new(i18n::t("export_log.scores_title")).strong().size(13.5).color(p.text_primary));
                            ui.add_space(6.0);
                            ui.columns(3, |cols| {
                                let w = (cols[0].available_width() - 6.0).max(90.0);
                                cols[0].label(RichText::new(i18n::t("export_log.score_low")).size(11.5).color(p.text_secondary));
                                cols[0].add(
                                    egui::TextEdit::singleline(&mut self.export_score_low)
                                        .desired_width(w)
                                        .hint_text(i18n::t("export_log.score_hint_low")),
                                );
                                cols[1].label(RichText::new(i18n::t("export_log.score_avg")).size(11.5).color(p.text_secondary));
                                cols[1].add(
                                    egui::TextEdit::singleline(&mut self.export_score_avg)
                                        .desired_width(w)
                                        .hint_text(i18n::t("export_log.score_hint_avg")),
                                );
                                cols[2].label(RichText::new(i18n::t("export_log.score_high")).size(11.5).color(p.text_secondary));
                                cols[2].add(
                                    egui::TextEdit::singleline(&mut self.export_score_high)
                                        .desired_width(w)
                                        .hint_text(i18n::t("export_log.score_hint_high")),
                                );
                            });
                        });

                        ui.add_space(8.0);

                        // Card 2: Opponent difficulty, Parfait usage, TT Class, Notes
                        card_box(ui, |ui| {
                            ui.label(RichText::new(i18n::t("export_log.diff_title")).strong().size(13.0).color(p.text_primary));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for (val, key) in [
                                    ("top", "export_log.diff_top"),
                                    ("middle", "export_log.diff_mid"),
                                    ("bottom", "export_log.diff_bot"),
                                ] {
                                    if tab_pill_btn(ui, &i18n::t(key), self.export_difficulty == val).clicked() {
                                        self.export_difficulty = val.to_string();
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.label(RichText::new(i18n::t("export_log.parfait_title")).strong().size(13.0).color(p.text_primary));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for (val, key) in [
                                    ("no", "export_log.parfait_no"),
                                    ("sometimes", "export_log.parfait_sometimes"),
                                    ("always", "export_log.parfait_always"),
                                ] {
                                    if tab_pill_btn(ui, &i18n::t(key), self.export_parfait == val).clicked() {
                                        self.export_parfait = val.to_string();
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(i18n::t("export_log.class_title")).strong().size(12.5).color(p.text_primary));
                                for cls in 1..=6 {
                                    let lbl = format!("Class {}", cls);
                                    if tab_pill_btn(ui, &lbl, self.export_tt_class == cls).clicked() {
                                        self.export_tt_class = cls;
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            ui.label(RichText::new(i18n::t("export_log.notes_label")).size(12.0).color(p.text_secondary));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.export_notes)
                                    .desired_width((ui.available_width() - 8.0).max(200.0))
                                    .hint_text(i18n::t("export_log.notes_hint")),
                            );
                        });

                        if !self.export_status_msg.is_empty() {
                            ui.add_space(8.0);
                            let col = match self.export_status_ok {
                                Some(true) => p.accent_green_text,
                                Some(false) => p.error_text,
                                None => p.text_primary,
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.add(egui::Label::new(RichText::new(&self.export_status_msg).size(12.0).color(col)).wrap());
                                if self.export_last_saved_path.is_some() && btn_secondary(ui, &i18n::t("export_log.btn_open_folder")).clicked() {
                                    do_open_folder = true;
                                }
                            });
                        }

                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            if btn_primary(ui, &i18n::t("export_log.btn_save_as")).clicked() {
                                do_save_as = true;
                            }
                            if btn_secondary(ui, &i18n::t("export_log.btn_quick_save")).clicked() {
                                do_quick_save = true;
                            }
                            if btn_secondary(ui, &i18n::t("export_log.btn_copy_json")).clicked() {
                                do_copy_json = true;
                            }
                            if btn_secondary(ui, &i18n::t("export_log.btn_close")).clicked() {
                                close_modal = true;
                            }
                        });
                    });
            });

        if do_save_as {
            let def_name = suggested_calibration_filename(&self.core.plan);
            if let Some(path) = save_json_file_dialog(&def_name) {
                self.save_calibration_log_to_path(&path);
            }
        }
        if do_quick_save {
            let def_name = suggested_calibration_filename(&self.core.plan);
            let target = self.core.app_dir.join("calibration_logs").join(def_name);
            self.save_calibration_log_to_path(&target);
        }
        if do_copy_json {
            match self.build_calibration_json_string() {
                Ok(json) => {
                    ctx.copy_text(json);
                    let msg = i18n::t("export_log.copied_ok");
                    self.export_status_ok = Some(true);
                    self.export_status_msg = msg.clone();
                    self.show_toast(msg);
                }
                Err(err) => {
                    let msg = i18n::tf("export_log.saved_err", &[&err]);
                    self.export_status_ok = Some(false);
                    self.export_status_msg = msg.clone();
                    self.show_toast(msg);
                }
            }
        }
        if do_open_folder {
            if let Some(path) = &self.export_last_saved_path {
                let _ = std::process::Command::new("explorer")
                    .arg(format!("/select,{}", path.display()))
                    .spawn();
            }
        }
        if close_modal {
            self.show_export_log_modal = false;
        }
    }
}

fn pick_exe_file_dialog() -> Option<PathBuf> {
    use libloading::{Library, Symbol};
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_custom_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    type FnGetOpenFileNameW = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;
    let lib = unsafe { Library::new("comdlg32.dll") }.ok()?;
    let func: Symbol<FnGetOpenFileNameW> = unsafe { lib.get(b"GetOpenFileNameW\0") }.ok()?;

    let mut file_buf = vec![0_u16; 1024];
    let filter: Vec<u16> = "Executable (*.exe)\0*.exe\0All files (*.*)\0*.*\0\0".encode_utf16().collect();
    let title_str = format!("{}\0", i18n::t("wizard.file_dialog_title"));
    let title: Vec<u16> = title_str.encode_utf16().collect();

    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: ptr::null_mut(),
        h_instance: ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: ptr::null_mut(),
        n_max_custom_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: ptr::null(),
        l_cust_data: 0,
        lpfn_hook: ptr::null(),
        lp_template_name: ptr::null(),
        pv_reserved: ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { func(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let nul_pos = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path_str = String::from_utf16_lossy(&file_buf[..nul_pos]);
    if path_str.is_empty() {
        None
    } else {
        Some(PathBuf::from(path_str))
    }
}

fn save_json_file_dialog(default_name: &str) -> Option<PathBuf> {
    use libloading::{Library, Symbol};
    use std::ffi::c_void;
    use std::ptr;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_custom_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    type FnGetSaveFileNameW = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;
    let lib = unsafe { Library::new("comdlg32.dll") }.ok()?;
    let func: Symbol<FnGetSaveFileNameW> = unsafe { lib.get(b"GetSaveFileNameW\0") }.ok()?;

    let mut file_buf = vec![0_u16; 1024];
    let def_u16: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = def_u16.len().min(file_buf.len().saturating_sub(1));
    file_buf[..copy_len].copy_from_slice(&def_u16[..copy_len]);

    let filter: Vec<u16> = "Calibration Log (*.json)\0*.json\0All files (*.*)\0*.*\0\0".encode_utf16().collect();
    let title_str = format!("{}\0", i18n::t("export_log.dialog_title"));
    let title: Vec<u16> = title_str.encode_utf16().collect();
    let def_ext: Vec<u16> = "json\0".encode_utf16().collect();

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: ptr::null_mut(),
        h_instance: ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: ptr::null_mut(),
        n_max_custom_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext.as_ptr(),
        l_cust_data: 0,
        lpfn_hook: ptr::null(),
        lp_template_name: ptr::null(),
        pv_reserved: ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe { func(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let nul_pos = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    let path_str = String::from_utf16_lossy(&file_buf[..nul_pos]);
    if path_str.is_empty() {
        None
    } else {
        Some(PathBuf::from(path_str))
    }
}

fn render_lang_selector(ui: &mut egui::Ui, id_salt: &str) -> Option<String> {
    let p = theme::palette();
    let cur = i18n::current_meta();
    let avail = i18n::available_locales();
    let mut picked: Option<String> = None;

    let btn = egui::Button::new(RichText::new(&cur.short).strong().size(11.5).color(p.btn_sec_fg))
        .fill(p.btn_sec_bg)
        .stroke(Stroke::new(1.0_f32, p.btn_sec_border))
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(34.0, 26.0));
    let resp = ui
        .add(btn)
        .on_hover_text(i18n::tf("lang.switch_tooltip", &[&cur.name]))
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    if avail.len() <= 2 {
        if resp.clicked() {
            if let Some(other) = avail.iter().find(|l| !l.code.eq_ignore_ascii_case(&cur.code)) {
                picked = Some(other.code.clone());
            }
        }
    } else {
        let popup_id = ui.make_persistent_id(id_salt);
        if resp.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        egui::popup::popup_below_widget(
            ui,
            popup_id,
            &resp,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.set_min_width(140.0);
                for loc in &avail {
                    let lbl = format!("{} — {}", loc.short, loc.name);
                    if ui.selectable_label(loc.code.eq_ignore_ascii_case(&cur.code), lbl).clicked() {
                        picked = Some(loc.code.clone());
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            },
        );
    }
    picked
}

fn render_theme_toggle_btn(ui: &mut egui::Ui) -> Option<ThemeMode> {
    let p = theme::palette();
    let cur = theme::current_mode();
    let (glyph, tip_key) = match cur {
        ThemeMode::Dark => ("☀", "theme.switch_to_light"),
        ThemeMode::Light => ("☾", "theme.switch_to_dark"),
    };
    let btn = egui::Button::new(RichText::new(glyph).strong().size(12.5).color(p.btn_sec_fg))
        .fill(p.btn_sec_bg)
        .stroke(Stroke::new(1.0_f32, p.btn_sec_border))
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(32.0, 26.0));
    if ui
        .add(btn)
        .on_hover_text(i18n::t(tip_key))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        Some(cur.toggle())
    } else {
        None
    }
}

fn render_lang_selector_full(ui: &mut egui::Ui, id_salt: &str, width: f32) -> Option<String> {
    let cur = i18n::current_meta();
    let avail = i18n::available_locales();
    let mut picked: Option<String> = None;
    egui::ComboBox::from_id_salt(id_salt)
        .width(width)
        .selected_text(format!("{} — {}", cur.short, cur.name))
        .show_ui(ui, |ui| {
            for loc in avail {
                let lbl = format!("{} — {}", loc.short, loc.name);
                if ui.selectable_label(loc.code.eq_ignore_ascii_case(&cur.code), lbl).clicked() {
                    picked = Some(loc.code);
                }
            }
        });
    picked
}

fn scenario_label(sid: i32, fallback: &str) -> &str {
    match sid {
        1 => "URA Finale",
        2 => "Unity Cup",
        3 => "Our Grand Concert",
        4 => "Trackblazer",
        5 => "Grand Masters",
        _ => if fallback.is_empty() { "Grand Masters" } else { fallback },
    }
}

const UV_FULL: egui::Rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

fn paint_text_pill(
    ui: &mut egui::Ui,
    text: RichText,
    bg: Color32,
    stroke: Stroke,
    corner_r: u8,
    pad_x: f32,
    pad_y: f32,
) -> egui::Response {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = Vec2::new(galley.size().x + pad_x * 2.0, galley.size().y + pad_y * 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(rect, CornerRadius::same(corner_r), bg, stroke, egui::StrokeKind::Inside);
        ui.painter()
            .galley(rect.min + Vec2::new(pad_x, pad_y), galley, Color32::WHITE);
    }
    resp
}

fn render_scenario_badge(ui: &mut egui::Ui, sid: i32, fallback: &str) {
    let bg = match sid {
        1 => Color32::from_rgb(46, 139, 60),
        2 => Color32::from_rgb(29, 116, 216),
        3 => Color32::from_rgb(124, 58, 237),
        4 => Color32::from_rgb(201, 42, 42),
        _ => Color32::from_rgb(194, 65, 12),
    };
    paint_text_pill(
        ui,
        RichText::new(scenario_label(sid, fallback)).strong().size(11.0).color(Color32::WHITE),
        bg,
        Stroke::NONE,
        6,
        7.0,
        2.5,
    );
}

fn status_pill(ui: &mut egui::Ui, text: &str, ok: bool) {
    let p = theme::palette();
    let (bg, fg, brd) = if ok {
        (p.accent_green_soft_bg, p.accent_green_text, p.accent_green_soft_border)
    } else {
        (p.accent_red_soft_bg, p.accent_red_text, p.accent_red_soft_border)
    };
    paint_text_pill(
        ui,
        RichText::new(text).size(11.5).strong().color(fg),
        bg,
        Stroke::new(1.0_f32, brd),
        12,
        10.0,
        4.0,
    );
}

fn color_pill(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32) {
    paint_text_pill(
        ui,
        RichText::new(text).strong().size(11.0).color(fg),
        bg,
        Stroke::NONE,
        6,
        7.0,
        2.5,
    );
}

fn card_box(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let p = theme::palette();
    let min_w = (ui.available_width() - 28.0).max(0.0);
    egui::Frame::new()
        .fill(p.card_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(min_w);
            add_contents(ui);
        });
}

fn format_eta(started: Option<Instant>, frac: f32) -> Option<String> {
    let st = started?;
    if frac <= 0.03 || frac >= 0.999 {
        return None;
    }
    let elapsed = st.elapsed().as_secs_f32();
    if elapsed < 1.0 {
        return None;
    }
    let rem = (elapsed * (1.0 - frac) / frac).round().max(1.0) as u64;
    if rem >= 60 {
        let m = rem / 60;
        let s = rem % 60;
        Some(i18n::tf("opt.prog.eta_min", &[&m.to_string(), &s.to_string()]))
    } else {
        Some(i18n::tf("opt.prog.eta_sec", &[&rem.to_string()]))
    }
}

fn render_progress_bar(
    ui: &mut egui::Ui,
    frac: f32,
    left_text: &str,
    right_text: &str,
    fill_color: Color32,
) {
    let p = theme::palette();
    let frac = frac.clamp(0.0, 1.0);
    let w = ui.available_width().max(180.0);
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(7), p.progress_track_bg);
    if frac > 0.0 {
        let mut fill_rect = rect;
        fill_rect.set_right(rect.left() + (rect.width() * frac).max(8.0).min(rect.width()));
        painter.rect_filled(fill_rect, CornerRadius::same(7), fill_color);
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.25_f32, p.progress_border),
        egui::StrokeKind::Inside,
    );

    let font = egui::FontId::proportional(11.5);
    let left_pos = egui::pos2(rect.left() + 10.0, rect.center().y);
    painter.text(left_pos, egui::Align2::LEFT_CENTER, left_text, font.clone(), p.progress_text);

    if !right_text.is_empty() {
        let right_pos = egui::pos2(rect.right() - 10.0, rect.center().y);
        painter.text(right_pos, egui::Align2::RIGHT_CENTER, right_text, font, p.progress_text);
    }
}

fn render_style_pill(ui: &mut egui::Ui, style_id: i32, style_name: &str) {
    let (bg, fg) = theme::style_pill_colors(style_id);
    color_pill(ui, style_name, bg, fg);
}

fn stat_card(ui: &mut egui::Ui, label: &str, value: &str, color: Color32, sub: Option<&str>) {
    stat_card_with_tip(ui, label, value, color, sub, None);
}

fn stat_card_with_tip(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    color: Color32,
    sub: Option<&str>,
    tooltip: Option<&str>,
) {
    let p = theme::palette();
    let min_w = (ui.available_width() - 28.0).max(0.0);
    let resp = egui::Frame::new()
        .fill(p.card_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(min_w);
            ui.label(RichText::new(label).size(11.5).color(p.text_muted));
            ui.label(RichText::new(value).strong().size(20.0).color(color));
            if let Some(s) = sub {
                ui.label(RichText::new(s).size(11.0).color(p.text_muted));
            }
        })
        .response;
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip);
    }
}

fn apt_chip(ui: &mut egui::Ui, label: &str, letter: &str, active: bool) {
    let p = theme::palette();
    let lbl_galley = egui::WidgetText::from(RichText::new(label).size(11.5).color(p.text_muted)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let let_galley = egui::WidgetText::from(RichText::new(letter).strong().size(12.5).color(p.apt_color(letter))).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let pad_x = 7.0_f32;
    let pad_y = 3.0_f32;
    let gap = 4.0_f32;
    let max_h = lbl_galley.size().y.max(let_galley.size().y);
    let total = Vec2::new(lbl_galley.size().x + gap + let_galley.size().x + pad_x * 2.0, max_h + pad_y * 2.0);
    let (rect, _) = ui.allocate_exact_size(total, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let bg = if active { p.accent_green_soft_bg } else { p.subcard_bg };
        let brd = if active { p.accent_green } else { p.border };
        ui.painter().rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0_f32, brd), egui::StrokeKind::Inside);
        let y_lbl = rect.center().y - lbl_galley.size().y * 0.5;
        let y_let = rect.center().y - let_galley.size().y * 0.5;
        let lbl_x = rect.left() + pad_x;
        let let_x = lbl_x + lbl_galley.size().x + gap;
        ui.painter().galley(egui::pos2(lbl_x, y_lbl), lbl_galley, p.text_primary);
        ui.painter().galley(egui::pos2(let_x, y_let), let_galley, p.text_primary);
    }
}

fn support_type_color(t: &str) -> Color32 {
    match t {
        "Speed" => Color32::from_rgb(14, 165, 233),
        "Stamina" => Color32::from_rgb(239, 68, 68),
        "Power" => Color32::from_rgb(245, 158, 11),
        "Guts" => Color32::from_rgb(236, 72, 153),
        "Wit" => Color32::from_rgb(33, 149, 68),
        "Pal" => Color32::from_rgb(139, 92, 246),
        "Group" => Color32::from_rgb(20, 184, 166),
        _ => Color32::from_rgb(71, 85, 105),
    }
}

fn render_stat_bar(ui: &mut egui::Ui, label: &str, proj: i32, target: i32, cap: i32) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.subcard_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).strong().size(11.5));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(proj.to_string()).strong().size(12.5).color(p.accent_red_text));
                });
            });
            ui.label(
                RichText::new(i18n::tf("modal.stat.target_cap", &[&target.to_string(), &cap.to_string()]))
                    .size(10.0)
                    .color(p.text_muted),
            );
            let frac = ((proj as f32) / (cap.max(1) as f32)).clamp(0.0, 1.0);
            ui.add(egui::ProgressBar::new(frac).desired_height(5.0).fill(p.progress_fill));
        });
}

fn bd_cell(ui: &mut egui::Ui, label: &str, val: &str, accent: bool) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.inset_bg)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.5).color(p.text_muted));
            ui.label(RichText::new(val).strong().size(12.5).color(if accent {
                p.accent_red_text
            } else {
                p.text_primary
            }));
        });
}

fn row_split_right(
    ui: &mut egui::Ui,
    min_h: f32,
    add_right: impl FnOnce(&mut egui::Ui),
    add_left: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, min_h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        add_right(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            add_left(ui);
        });
    });
}

fn row_split_right_top(
    ui: &mut egui::Ui,
    add_right: impl FnOnce(&mut egui::Ui),
    add_left: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width();
    ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::right_to_left(egui::Align::Min), |ui| {
        add_right(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
            add_left(ui);
        });
    });
}

fn find_skill_in_runner<'a>(run: &'a RunnerPlan, sid: i32) -> Option<&'a RecommendedSkillItem> {
    if let Some(sk) = run.recommended_skills.iter().find(|s| s.skill_id == sid) {
        return Some(sk);
    }
    for dc in &run.deck.cards {
        if let Some(sk) = dc.key_skill_tiers.iter().find(|s| s.skill_id == sid) {
            return Some(sk);
        }
    }
    run.awakening_unlock_items.iter().find(|s| s.skill_id == sid)
}

fn placeholder_box(ui: &mut egui::Ui, size: Vec2) {
    let p = theme::palette();
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        p.placeholder_bg,
        Stroke::new(1.0_f32, p.placeholder_border),
        egui::StrokeKind::Middle,
    );
}

fn btn_primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    btn_primary_enabled(ui, true, text)
}

fn btn_primary_enabled(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().color(p.accent_green_btn_fg))
        .fill(p.accent_green)
        .stroke(Stroke::new(1.0_f32, p.accent_green_hover))
        .corner_radius(CornerRadius::same(7));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_primary_lg(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().size(13.5).color(p.accent_green_btn_fg))
        .fill(p.accent_green)
        .stroke(Stroke::new(1.0_f32, p.accent_green_hover))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_amber_enabled(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().color(p.accent_red_btn_fg))
        .fill(p.accent_red)
        .stroke(Stroke::new(1.0_f32, p.accent_red_hover))
        .corner_radius(CornerRadius::same(7));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_accent2_lg(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().size(13.5).color(p.accent_red_btn_fg))
        .fill(p.accent_red)
        .stroke(Stroke::new(1.0_f32, p.accent_red_hover))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_secondary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).color(p.btn_sec_fg))
        .fill(p.btn_sec_bg)
        .stroke(Stroke::new(1.0_f32, p.btn_sec_border))
        .corner_radius(CornerRadius::same(7));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_secondary_lg_enabled(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().size(13.5).color(p.btn_sec_fg))
        .fill(p.btn_sec_bg)
        .stroke(Stroke::new(1.0_f32, p.btn_sec_border))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_danger(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().color(p.danger_fg))
        .fill(p.danger_bg)
        .stroke(Stroke::new(1.0_f32, p.danger_border))
        .corner_radius(CornerRadius::same(7));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_danger_enabled(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).strong().color(Color32::WHITE))
        .fill(p.accent_red)
        .stroke(Stroke::new(1.0_f32, p.accent_red_hover))
        .corner_radius(CornerRadius::same(7));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn btn_copy_chip(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let p = theme::palette();
    let btn = egui::Button::new(RichText::new(text).monospace().size(11.0).color(p.copy_chip_fg))
        .fill(p.copy_chip_bg)
        .stroke(Stroke::new(1.0_f32, p.copy_chip_border))
        .corner_radius(CornerRadius::same(6))
        .min_size(Vec2::new(0.0, 22.0));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn tab_pill_btn(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let p = theme::palette();
    let (fg, bg, brd) = if active {
        (p.tab_active_fg, p.tab_active_bg, p.tab_active_border)
    } else {
        (p.tab_inactive_fg, p.tab_inactive_bg, p.tab_inactive_border)
    };
    let btn = egui::Button::new(RichText::new(label).strong().size(12.5).color(fg))
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, brd))
        .corner_radius(CornerRadius::same(8));
    ui.add(btn).on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn dm_cell(ui: &mut egui::Ui, label: &str, val: &str) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.inset_bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(4, 3))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(label).size(9.5).color(p.text_muted)).truncate());
            ui.add(egui::Label::new(RichText::new(val).strong().size(11.0)).truncate());
        });
}

fn atomic_icon_button(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    img_cache: &mut ImageCache,
    icon_id: i32,
    text: RichText,
    icon_px: f32,
    pad_x: f32,
    pad_y: f32,
    corner_r: u8,
    bg: Color32,
    bg_hover: Color32,
    stroke: Stroke,
    stroke_hover: Stroke,
    star_color: Color32,
) -> Option<egui::Rect> {
    let max_text_w = (ui.available_width() - pad_x * 2.0 - icon_px - 6.0).max(56.0);
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        max_text_w,
        egui::TextStyle::Body,
    );
    let gap = 4.0_f32;
    let content_h = galley.size().y.max(icon_px);
    let total = Vec2::new(pad_x * 2.0 + icon_px + gap + galley.size().x, pad_y * 2.0 + content_h);
    let (rect, resp) = ui.allocate_exact_size(total, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let tex_id = img_cache.get(ImageKey::Skill(icon_id), ctx).map(|t| t.id());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        ui.painter().rect(
            rect,
            CornerRadius::same(corner_r),
            if hovered { bg_hover } else { bg },
            if hovered { stroke_hover } else { stroke },
            egui::StrokeKind::Inside,
        );
        let icon_pos = egui::pos2(rect.left() + pad_x, rect.center().y - icon_px * 0.5);
        let icon_rect = egui::Rect::from_min_size(icon_pos, Vec2::splat(icon_px));
        if let Some(tid) = tex_id {
            ui.painter().image(tid, icon_rect, UV_FULL, Color32::WHITE);
        } else {
            let star_g = egui::WidgetText::from(RichText::new("★").size((icon_px - 3.0).max(10.0)).color(star_color))
                .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
            let sp = egui::pos2(icon_rect.center().x - star_g.size().x * 0.5, icon_rect.center().y - star_g.size().y * 0.5);
            ui.painter().galley(sp, star_g, star_color);
        }
        let text_pos = egui::pos2(icon_rect.right() + gap, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, Color32::WHITE);
    }
    if resp.clicked() { Some(rect) } else { None }
}

fn render_skill_chip_btn(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    img_cache: &mut ImageCache,
    icon_id: i32,
    text: &str,
) -> Option<egui::Rect> {
    let p = theme::palette();
    atomic_icon_button(
        ui,
        ctx,
        img_cache,
        icon_id,
        RichText::new(text).size(12.0).color(p.skill_chip_fg),
        16.0,
        7.0,
        3.0,
        6,
        p.skill_chip_bg,
        p.skill_chip_hover,
        Stroke::new(1.0_f32, p.skill_chip_border),
        Stroke::new(1.0_f32, p.accent_green_hover),
        p.accent_red_text,
    )
}

fn mini_skill_button(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    img_cache: &mut ImageCache,
    icon_id: i32,
    name: &str,
    bg: Color32,
    fg: Color32,
) -> Option<egui::Rect> {
    let p = theme::palette();
    atomic_icon_button(
        ui,
        ctx,
        img_cache,
        icon_id,
        RichText::new(name).strong().size(11.0).color(fg),
        14.0,
        5.0,
        2.5,
        5,
        bg,
        bg,
        Stroke::NONE,
        Stroke::new(1.0_f32, p.accent_green_hover),
        fg,
    )
}

fn paint_rainbow_bg(painter: &egui::Painter, idx: egui::layers::ShapeIdx, rect: egui::Rect, alpha: u8) {
    let stops = [
        (0.00_f32, Color32::from_rgba_unmultiplied(254, 215, 226, alpha)), // pink
        (0.25_f32, Color32::from_rgba_unmultiplied(254, 240, 199, alpha)), // warm gold
        (0.50_f32, Color32::from_rgba_unmultiplied(209, 250, 229, alpha)), // mint
        (0.75_f32, Color32::from_rgba_unmultiplied(219, 234, 254, alpha)), // sky
        (1.00_f32, Color32::from_rgba_unmultiplied(237, 233, 254, alpha)), // lavender
    ];
    let inner = rect.shrink(1.5);
    let mut mesh = egui::epaint::Mesh::default();
    let uv = egui::epaint::WHITE_UV;
    for &(t, col) in &stops {
        let x = egui::lerp(inner.left()..=inner.right(), t);
        mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(x, inner.top()), uv, color: col });
        mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(x, inner.bottom()), uv, color: col });
    }
    for i in 0..(stops.len() - 1) {
        let base = (i * 2) as u32;
        mesh.add_triangle(base, base + 2, base + 1);
        mesh.add_triangle(base + 1, base + 2, base + 3);
    }
    painter.set(idx, egui::Shape::mesh(mesh));
}

fn render_skill_pill(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    img_cache: &mut ImageCache,
    sk: &RecommendedSkillItem,
    selected: bool,
) -> Option<egui::Rect> {
    let (bg, brd, fg) = match sk.color_tier.as_str() {
        "rainbow" => (Color32::from_rgb(212, 240, 232), Color32::from_rgb(168, 85, 247), Color32::from_rgb(15, 23, 42)),
        "pink" => (Color32::from_rgb(251, 207, 232), Color32::from_rgb(219, 39, 119), Color32::from_rgb(80, 7, 36)),
        "gold" => (Color32::from_rgb(253, 224, 71), Color32::from_rgb(217, 119, 6), Color32::from_rgb(69, 26, 3)),
        _ => (Color32::from_rgb(226, 232, 240), Color32::from_rgb(148, 163, 184), Color32::from_rgb(15, 23, 42)),
    };

    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let grad_idx = if sk.color_tier == "rainbow" {
        Some(ui.painter().add(egui::Shape::Noop))
    } else {
        None
    };

    let avail_w = ui.available_width().max(120.0);
    let resp = egui::Frame::new()
        .inner_margin(Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.set_width((avail_w - 18.0).max(100.0));
            ui.set_max_width((avail_w - 18.0).max(100.0));
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if let Some(tex) = img_cache.get(ImageKey::Skill(sk.icon_id), ctx) {
                        ui.add(egui::Image::new((tex.id(), tex.size_vec2())).fit_to_exact_size(Vec2::new(20.0, 20.0)));
                    } else {
                        ui.label(RichText::new("★").size(12.0).color(fg));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{}{}{}",
                                sk.name,
                                if sk.is_locked { " 🔒" } else { "" },
                                if sk.is_sp_trap { " ⚠" } else { "" }
                            ))
                                .strong()
                                .size(12.5)
                                .color(fg),
                        )
                        .truncate(),
                    );
                });
                let eff_line = if sk.tt_per_100_sp > 0 {
                    format!(
                        "[{}] {} SP · {}/100 · {}%",
                        sk.value_tier, sk.total_sp_cost, sk.tt_per_100_sp, sk.reliability_pct
                    )
                } else {
                    format!(
                        "[{}] Free · {} · {}%",
                        sk.value_tier, sk.skill_type_label, sk.reliability_pct
                    )
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(eff_line)
                            .size(10.5)
                            .color(fg),
                    )
                    .truncate(),
                );
            });
        })
        .response;

    let sp_tip = if sk.is_own_unique || sk.total_sp_cost == 0 {
        i18n::t("modal.skills.sp_free")
    } else {
        i18n::tf("modal.skills.sp_hint_note", &[&sk.total_sp_cost.to_string(), &sk.hint_lv3_sp_cost.to_string()])
    };
    let click = ui
        .interact(resp.rect, ui.next_auto_id(), egui::Sense::click())
        .on_hover_text(i18n::tf(
            "modal.skills.hover_tip",
            &[
                &sk.name,
                &sk.skill_type_label,
                &sk.source,
                &sp_tip,
                &sk.tt_per_100_sp.to_string(),
                &sk.reliability_pct.to_string(),
            ],
        ))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = click.hovered();
    let p = theme::palette();
    let final_brd = if selected {
        p.accent_green
    } else if hovered {
        p.accent_green_hover
    } else {
        brd
    };
    let brd_w = if selected {
        2.5_f32
    } else if hovered {
        2.0_f32
    } else {
        1.5_f32
    };
    let alpha = if sk.is_locked { 185 } else { 255 };
    let fill = Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), alpha);

    ui.painter().set(
        bg_idx,
        egui::epaint::RectShape::new(
            resp.rect,
            CornerRadius::same(8),
            fill,
            Stroke::new(brd_w, final_brd),
            egui::StrokeKind::Inside,
        ),
    );
    if let Some(g_idx) = grad_idx {
        paint_rainbow_bg(ui.painter(), g_idx, resp.rect, alpha);
    }

    if click.clicked() { Some(resp.rect) } else { None }
}

fn tier_label(tier: &str) -> String {
    match tier {
        "rainbow" => i18n::t("tier.rainbow"),
        "pink" => i18n::t("tier.pink"),
        "gold" => i18n::t("tier.gold"),
        _ => i18n::t("tier.white"),
    }
}

fn fmt_num(v: f64) -> String {
    let n = v.round() as i64;
    let sign = if n < 0 { "-" } else { "" };
    let s = n.abs().to_string();
    let bytes = s.as_bytes();
    let mut out = String::new();
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(b as char);
    }
    format!("{}{}", sign, out)
}
