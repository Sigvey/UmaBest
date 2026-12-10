use crate::models::*;
use crate::score_engine::{
    compute_course_pool_stamina_survival, compute_runner_race_strength, compute_skill_activation_variance,
    effective_team_runner_rating, evaluate_team_15_for_factor, SlotRunnerSummary, AVG_OPPONENT_RATING_FACTOR,
    MID_OPP_ROLL_SIGMA_FACTOR, TOP_OPPONENT_RATING_FACTOR, TOP_OPP_ROLL_SIGMA_FACTOR, WEEKLY_HIGH_SCORE_Z,
};
use crate::skill_eval::evaluate_skill;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

pub const BOTTOM_OPPONENT_RATING_FACTOR: f64 = 0.95;

#[derive(Clone, Debug, Default, Serialize)]
pub struct CalibrationFeedback {
    pub tt_class: i32,
    pub opponent_difficulty: String,
    pub uses_parfait: String,
    pub raw_score_low: String,
    pub raw_score_avg: String,
    pub raw_score_high: String,
    pub actual_score_low: Option<i64>,
    pub actual_score_avg: Option<i64>,
    pub actual_score_high: Option<i64>,
    pub notes: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ModelConstantsSummary {
    pub top_opp_factor: f64,
    pub mid_opp_factor: f64,
    pub bottom_opp_factor: f64,
    pub weekly_high_score_z: f64,
    pub top_opp_roll_sigma_factor: f64,
    pub mid_opp_roll_sigma_factor: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SupportLevelHistogram {
    pub total_supports: usize,
    pub ge_20: usize,
    pub ge_25: usize,
    pub ge_30: usize,
    pub ge_35: usize,
    pub ge_40: usize,
    pub ge_45: usize,
    pub ge_50: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AccountSummaryExport {
    pub owned_cards_count: usize,
    pub owned_supports_count: usize,
    pub veterans_count: usize,
    pub following_friends_count: usize,
    pub last_dump_time: String,
    pub support_bonus_pct: f64,
    pub support_level_histogram: SupportLevelHistogram,
    pub top_15_unique_veteran_raw_rating_sum: i32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct DifficultyEvalSummary {
    pub difficulty: String,
    pub opp_rating_factor: f64,
    pub team_rating_effective: i32,
    pub opp_bonus_pct: f64,
    pub streak_bonus_pct: f64,
    pub team_multiplier: f64,
    pub avg_total_score: f64,
    pub peak_total_score: f64,
    pub ticket_sigma: f64,
    pub cat_win_probs_pct: [i32; 5],
    pub cat_avg_scores: [f64; 5],
    pub cat_peak_scores: [f64; 5],
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct FeedbackDeltaSummary {
    pub selected_difficulty: String,
    pub model_avg: f64,
    pub model_peak: f64,
    pub model_sigma: f64,
    pub avg_delta: Option<f64>,
    pub avg_delta_pct: Option<f64>,
    pub high_vs_peak_delta: Option<f64>,
    pub high_vs_peak_delta_pct: Option<f64>,
    pub low_vs_avg_minus_1_5_sigma: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TeamTotalsBreakdown {
    pub placement_pts: f64,
    pub win_margin_pts: f64,
    pub std_time_pts: f64,
    pub skill_activation_pts: f64,
    pub max_possible_skill_pts: f64,
    pub effective_skill_proc_ratio: f64,
    pub good_positioning_pts: f64,
    pub start_and_time_pts: f64,
    pub ace_bonus_pts: f64,
    pub base_total_pts: f64,
    pub sweep_bonus_base: f64,
    pub total_skills: i32,
    pub dead_skills: i32,
    pub expected_procs: f64,
    pub style_clashes: i32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RunnerSkillTelemetry {
    pub skill_id: i32,
    pub name: String,
    pub rarity: i32,
    pub level: i32,
    pub tier: String,
    pub is_compatible: bool,
    pub is_sp_trap: bool,
    pub is_dead: bool,
    pub condition_prob: f64,
    pub wit_prob: f64,
    pub effective_proc_prob: f64,
    pub base_trigger_pts: f64,
    pub expected_tt_pts: f64,
    pub race_perf_bonus: f64,
    pub recovery_hp_pct: f64,
    pub condition_1: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CurrentRunnerTelemetry {
    pub slot_key: String,
    pub slot_index: usize,
    pub is_ace: bool,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub scenario_id: i32,
    pub rarity: i32,
    pub style_id: i32,
    pub style_name: String,
    pub speed: i32,
    pub stamina: i32,
    pub power: i32,
    pub guts: i32,
    pub wit: i32,
    pub surface_apt: String,
    pub distance_apt: String,
    pub style_apt: String,
    pub raw_rank_score: i32,
    pub effective_team_rating: i32,
    pub race_strength: f64,
    pub stamina_survival_ratio: f64,
    pub stamina_deficit_ratio: f64,
    pub has_concentration: bool,
    pub has_style_clash: bool,
    pub placement_pts: f64,
    pub win_margin_pts: f64,
    pub std_time_pts: f64,
    pub good_positioning_pts: f64,
    pub start_and_time_pts: f64,
    pub skill_activation_pts: f64,
    pub max_possible_skill_pts: f64,
    pub ace_bonus_pts: f64,
    pub base_total_pts: f64,
    pub avg_multiplied_pts: f64,
    pub peak_multiplied_pts: f64,
    pub runner_sigma: f64,
    pub skill_var: f64,
    pub placement_var: f64,
    pub wit_proc_pct: i32,
    pub expected_skill_procs: f64,
    pub skill_count: i32,
    pub dead_skill_count: i32,
    pub warnings: String,
    pub skills: Vec<RunnerSkillTelemetry>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CurrentCategoryTelemetry {
    pub category_index: usize,
    pub category_id: String,
    pub avg_category_score: f64,
    pub peak_category_score: f64,
    pub category_team_bonus_pts: f64,
    pub win_prob_pct: i32,
    pub sweep_bonus_base: f64,
    pub cat_placement_std_var: f64,
    pub sweep_bonus_var: f64,
    pub runners: Vec<CurrentRunnerTelemetry>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PredictedCurrentTeamExport {
    pub team_rating_effective: i32,
    pub team_rating_raw_sum: i32,
    pub team_rank: String,
    pub support_bonus_pct: f64,
    pub chosen_opp_bonus_pct: f64,
    pub chosen_team_multiplier: f64,
    pub predicted_avg_score: f64,
    pub predicted_weekly_peak_score: f64,
    pub base_score_sum: f64,
    pub difficulty_scenarios: Vec<DifficultyEvalSummary>,
    pub deltas_vs_user_feedback: FeedbackDeltaSummary,
    pub totals_breakdown: TeamTotalsBreakdown,
    pub categories: Vec<CurrentCategoryTelemetry>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PlanRunnerCompactExport {
    pub slot_key: String,
    pub is_ace: bool,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub style_id: i32,
    pub style_name: String,
    pub scenario_short: String,
    pub deck_pattern: String,
    pub speed: i32,
    pub stamina: i32,
    pub power: i32,
    pub guts: i32,
    pub wit: i32,
    pub sp_budget: i32,
    pub projected_rank_score: i32,
    pub expected_tt_score: f64,
    pub skill_activation_pts: f64,
    pub expected_skill_procs: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PlanCategoryCompactExport {
    pub category_index: usize,
    pub category_id: String,
    pub recommended_scenario_short: String,
    pub win_prob_pct: i32,
    pub avg_category_score: f64,
    pub total_category_score: f64,
    pub runners: Vec<PlanRunnerCompactExport>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct PredictedOptimalPlanExport {
    pub planned_team_rating: i32,
    pub planned_team_rank: String,
    pub expected_avg_tt_score: f64,
    pub total_expected_tt_score: f64,
    pub opponent_bonus_pct: f64,
    pub win_streak_bonus_pct: f64,
    pub team_score_multiplier: f64,
    pub any_previous_scenario_better: bool,
    pub categories: Vec<PlanCategoryCompactExport>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CalibrationLogReport {
    pub schema_version: String,
    pub app_version: String,
    pub exported_at: String,
    pub master_db_loaded: bool,
    pub latest_scenario_id: i32,
    pub latest_scenario_name: String,
    pub scenario_mode: String,
    pub user_feedback: CalibrationFeedback,
    pub model_constants: ModelConstantsSummary,
    pub account_summary: AccountSummaryExport,
    pub predicted_current_team: PredictedCurrentTeamExport,
    pub predicted_optimal_plan: PredictedOptimalPlanExport,
}

pub fn parse_score_input(raw: &str) -> Option<i64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let val = cleaned.parse::<i64>().ok()?;
    if val > 0 {
        Some(val)
    } else {
        None
    }
}

pub fn suggested_calibration_filename(plan: &TeamTrialsPlan) -> String {
    let ts = chrono::Local::now().format("%Y%m%d_%H%M");
    let rank_clean: String = plan
        .current_team_rank
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let suffix = if rank_clean.is_empty() { "team" } else { &rank_clean };
    format!("umabest_calibration_{}_{}.json", ts, suffix)
}

fn parse_apt_letter_code(letter: &str) -> i32 {
    match letter.trim().to_ascii_uppercase().as_str() {
        "S" => 8,
        "A" => 7,
        "B" => 6,
        "C" => 5,
        "D" => 4,
        "E" => 3,
        "F" => 2,
        _ => 1,
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

pub fn build_calibration_report(
    master: &MasterData,
    account: &AccountData,
    plan: &TeamTrialsPlan,
    feedback: &CalibrationFeedback,
) -> CalibrationLogReport {
    let mut hist = SupportLevelHistogram {
        total_supports: account.owned_supports.len(),
        ..Default::default()
    };
    for osc in &account.owned_supports {
        let lv = osc.level;
        if lv >= 20 { hist.ge_20 += 1; }
        if lv >= 25 { hist.ge_25 += 1; }
        if lv >= 30 { hist.ge_30 += 1; }
        if lv >= 35 { hist.ge_35 += 1; }
        if lv >= 40 { hist.ge_40 += 1; }
        if lv >= 45 { hist.ge_45 += 1; }
        if lv >= 50 { hist.ge_50 += 1; }
    }

    let mut best_by_chara: HashMap<i32, i32> = HashMap::new();
    for v in &account.veterans {
        best_by_chara
            .entry(v.chara_id)
            .and_modify(|cur| *cur = (*cur).max(v.rank_score))
            .or_insert(v.rank_score);
    }
    let mut top_ranks: Vec<i32> = best_by_chara.into_values().collect();
    top_ranks.sort_unstable_by(|a, b| b.cmp(a));
    let top_15_sum: i32 = top_ranks.into_iter().take(15).sum();

    let vet_by_id: HashMap<i64, &TrainedChara> = account
        .veterans
        .iter()
        .map(|v| (v.trained_chara_id, v))
        .collect();

    let mut vet_grid: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
    let mut raw_rank_sum = 0_i32;

    struct ExtraRunnerMetrics {
        scenario_id: i32,
        rarity: i32,
        effective_team_rating: i32,
        race_strength: f64,
        stamina_survival_ratio: f64,
        stamina_deficit_ratio: f64,
        has_concentration: bool,
        max_possible_skill_pts: f64,
        skill_var: f64,
        skills: Vec<RunnerSkillTelemetry>,
    }

    let mut extra_per_cat: [Vec<ExtraRunnerMetrics>; 5] = Default::default();

    for (cat_i, cat) in plan.current_team.categories.iter().take(5).enumerate() {
        let pool = &master.track_pools[cat_i.min(4)];
        for (sl_i, run) in cat.runners.iter().take(3).enumerate() {
            raw_rank_sum += run.rank_score;
            let vet_opt = vet_by_id.get(&run.trained_chara_id).copied();

            let (surf_apt, dist_apt, st_apt) = if let Some(v) = vet_opt {
                let s = if cat_i == 4 { v.proper_dirt } else { v.proper_turf };
                let d = match cat_i {
                    0 => v.proper_short,
                    2 => v.proper_medium,
                    3 => v.proper_long,
                    _ => v.proper_mile,
                };
                let st = match run.style_id {
                    1 => v.proper_front,
                    2 => v.proper_pace,
                    3 => v.proper_late,
                    _ => v.proper_end,
                };
                (s, d, st)
            } else {
                (
                    parse_apt_letter_code(&run.surface_apt),
                    parse_apt_letter_code(&run.distance_apt),
                    parse_apt_letter_code(&run.style_apt),
                )
            };

            let dist_s_prob = if dist_apt >= 8 { 1.0 } else { 0.0 };
            let eff_rating = effective_team_runner_rating(run.rank_score, surf_apt, dist_apt, dist_s_prob, st_apt);

            let mut skill_evals = Vec::new();
            let mut skill_rows = Vec::new();
            let mut has_conc = false;
            let mut rec_hp_pct = 0.0;
            let mut race_perf = 0.0;
            let mut max_possible_sk_pts = 0.0;

            if let Some(v) = vet_opt {
                for &sk_id in &v.skill_ids {
                    let lv = v.skill_levels.get(&sk_id).copied().unwrap_or(1);
                    let se = evaluate_skill(master, sk_id, cat_i, run.style_id, run.wiz, v.rarity, lv);
                    if se.is_concentration {
                        has_conc = true;
                    }
                    if se.is_compatible {
                        max_possible_sk_pts += se.base_trigger_pts;
                        race_perf += se.race_perf_bonus * se.effective_proc_prob;
                        if se.is_recovery {
                            let hp = if se.recovery_hp_pct > 0.0 {
                                se.recovery_hp_pct
                            } else if se.is_gold_or_evolved {
                                0.055
                            } else {
                                0.015
                            };
                            rec_hp_pct += hp * se.effective_proc_prob;
                        }
                    }
                    let ms = master.skills.get(&sk_id);
                    let rarity = ms.map(|s| s.rarity).unwrap_or(1);
                    let tier = if se.is_native_unique {
                        "rainbow"
                    } else if se.is_evolved_pink || rarity >= 6 {
                        "pink"
                    } else if rarity == 2 {
                        "gold"
                    } else {
                        "white"
                    }
                    .to_string();
                    let is_dead = !se.is_compatible || se.is_sp_trap || (!se.is_native_unique && se.effective_proc_prob < 0.35);
                    skill_rows.push(RunnerSkillTelemetry {
                        skill_id: sk_id,
                        name: ms.map(|s| s.name.clone()).unwrap_or_else(|| master.get_skill_name(sk_id)),
                        rarity,
                        level: lv,
                        tier,
                        is_compatible: se.is_compatible,
                        is_sp_trap: se.is_sp_trap,
                        is_dead,
                        condition_prob: round4(se.condition_prob),
                        wit_prob: round4(se.wit_prob),
                        effective_proc_prob: round4(se.effective_proc_prob),
                        base_trigger_pts: se.base_trigger_pts,
                        expected_tt_pts: round2(se.expected_tt_score),
                        race_perf_bonus: round2(se.race_perf_bonus),
                        recovery_hp_pct: round4(se.recovery_hp_pct),
                        condition_1: ms.map(|s| s.condition_1.clone()).unwrap_or_default(),
                    });
                    skill_evals.push(se);
                }
            } else {
                // Fallback from already-audited skill_details
                for sd in &run.skill_details {
                    let se = evaluate_skill(master, sd.skill_id, cat_i, run.style_id, run.wiz, 3, 1);
                    if se.is_concentration {
                        has_conc = true;
                    }
                    if se.is_compatible {
                        max_possible_sk_pts += se.base_trigger_pts;
                        race_perf += se.race_perf_bonus * se.effective_proc_prob;
                    }
                    skill_rows.push(RunnerSkillTelemetry {
                        skill_id: sd.skill_id,
                        name: sd.name.clone(),
                        rarity: master.skills.get(&sd.skill_id).map(|s| s.rarity).unwrap_or(1),
                        level: 1,
                        tier: sd.color_tier.clone(),
                        is_compatible: sd.is_compatible,
                        is_sp_trap: sd.is_sp_trap,
                        is_dead: sd.is_dead,
                        condition_prob: round4(se.condition_prob),
                        wit_prob: round4(se.wit_prob),
                        effective_proc_prob: round4(se.effective_proc_prob),
                        base_trigger_pts: se.base_trigger_pts,
                        expected_tt_pts: sd.expected_tt_pts as f64,
                        race_perf_bonus: round2(se.race_perf_bonus),
                        recovery_hp_pct: round4(se.recovery_hp_pct),
                        condition_1: master.skills.get(&sd.skill_id).map(|s| s.condition_1.clone()).unwrap_or_default(),
                    });
                    skill_evals.push(se);
                }
            }

            let (sta_surv, sta_def) = compute_course_pool_stamina_survival(
                pool,
                cat_i,
                run.style_id,
                dist_apt,
                dist_s_prob,
                run.speed,
                run.stamina,
                run.guts,
                run.wiz,
                rec_hp_pct,
            );
            let race_strength = compute_runner_race_strength(
                pool,
                cat_i,
                run.style_id,
                surf_apt,
                dist_apt,
                dist_s_prob,
                st_apt,
                run.speed,
                run.stamina,
                run.power,
                run.guts,
                run.wiz,
                rec_hp_pct,
                race_perf,
            );
            let skill_var = compute_skill_activation_variance(&skill_evals);

            vet_grid[cat_i][sl_i] = Some(SlotRunnerSummary {
                style_id: run.style_id,
                race_strength,
                rank_score: run.rank_score,
                surf_apt,
                dist_apt,
                dist_s_prob,
                st_apt,
                speed: run.speed,
                wit: run.wiz,
                skill_pts: run.score_breakdown.skill_activation_pts,
                skill_var,
                has_concentration: has_conc,
                extra_penalty_base: 0.0,
            });

            extra_per_cat[cat_i].push(ExtraRunnerMetrics {
                scenario_id: vet_opt.map(|v| v.scenario_id).unwrap_or(0),
                rarity: vet_opt.map(|v| v.rarity).unwrap_or(3),
                effective_team_rating: eff_rating,
                race_strength,
                stamina_survival_ratio: round4(sta_surv),
                stamina_deficit_ratio: round4(sta_def),
                has_concentration: has_conc,
                max_possible_skill_pts: max_possible_sk_pts,
                skill_var,
                skills: skill_rows,
            });
        }
    }

    let difficulties = [
        ("top", TOP_OPPONENT_RATING_FACTOR),
        ("middle", AVG_OPPONENT_RATING_FACTOR),
        ("bottom", BOTTOM_OPPONENT_RATING_FACTOR),
    ];
    let mut diff_summaries = Vec::with_capacity(3);
    let mut selected_eval = None;

    for &(label, factor) in &difficulties {
        let ev = evaluate_team_15_for_factor(&vet_grid, plan.support_bonus_pct, factor, true, true);
        let mut cat_wins = [0_i32; 5];
        let mut cat_avgs = [0.0_f64; 5];
        let mut cat_peaks = [0.0_f64; 5];
        for c in 0..5 {
            cat_wins[c] = (ev.outcomes[c].p_win * 100.0).round() as i32;
            cat_avgs[c] = ev.cat_avg[c].round();
            cat_peaks[c] = ev.cat_peak[c].round();
        }
        diff_summaries.push(DifficultyEvalSummary {
            difficulty: label.to_string(),
            opp_rating_factor: factor,
            team_rating_effective: ev.team_rating,
            opp_bonus_pct: ev.opp_bonus_pct,
            streak_bonus_pct: ev.streak_bonus_pct,
            team_multiplier: ev.team_multiplier,
            avg_total_score: ev.avg_total_score.round(),
            peak_total_score: ev.peak_total_score.round(),
            ticket_sigma: ev.ticket_sigma.round(),
            cat_win_probs_pct: cat_wins,
            cat_avg_scores: cat_avgs,
            cat_peak_scores: cat_peaks,
        });
        if feedback.opponent_difficulty.eq_ignore_ascii_case(label) || (label == "top" && selected_eval.is_none()) {
            selected_eval = Some(ev);
        }
    }

    let sel_ev = selected_eval.unwrap_or_else(|| {
        evaluate_team_15_for_factor(&vet_grid, plan.support_bonus_pct, TOP_OPPONENT_RATING_FACTOR, true, true)
    });
    let sel_label = match feedback.opponent_difficulty.as_str() {
        "middle" | "bottom" => feedback.opponent_difficulty.clone(),
        _ => "top".to_string(),
    };
    let model_avg = sel_ev.avg_total_score.round();
    let model_peak = sel_ev.peak_total_score.round();
    let model_sigma = sel_ev.ticket_sigma.round();

    let avg_delta = feedback.actual_score_avg.map(|a| (model_avg - a as f64).round());
    let avg_delta_pct = feedback
        .actual_score_avg
        .filter(|&a| a > 0)
        .map(|a| round2(((model_avg - a as f64) / (a as f64)) * 100.0));
    let high_vs_peak_delta = feedback.actual_score_high.map(|h| (model_peak - h as f64).round());
    let high_vs_peak_delta_pct = feedback
        .actual_score_high
        .filter(|&h| h > 0)
        .map(|h| round2(((model_peak - h as f64) / (h as f64)) * 100.0));
    let low_vs_avg_minus_1_5_sigma = feedback
        .actual_score_low
        .map(|l| ((model_avg - 1.5 * model_sigma).round() - l as f64).round());

    let mut totals = TeamTotalsBreakdown::default();
    let mut cat_telemetry = Vec::with_capacity(plan.categories.len());

    for (cat_i, cat) in plan.categories.iter().enumerate() {
        let _ = (cat_i, cat);
    }

    for (cat_i, cat) in plan.current_team.categories.iter().take(5).enumerate() {
        let outcome = &sel_ev.outcomes[cat_i];
        totals.sweep_bonus_base += outcome.sweep_bonus_base;

        let mut runners_out = Vec::with_capacity(cat.runners.len());
        for (sl_i, run) in cat.runners.iter().take(3).enumerate() {
            let ex = extra_per_cat[cat_i].get(sl_i);
            let win_m = outcome.runner_win_margin_pts[sl_i];
            let pl_only = outcome.runner_placement_pts[sl_i];
            let st_pts = outcome.runner_std_time_pts[sl_i];
            let sk_pts = run.score_breakdown.skill_activation_pts;
            let gp_pts = run.score_breakdown.good_positioning_pts;
            let start_only = run.score_breakdown.start_and_time_pts;
            let ace_pts = run.score_breakdown.ace_bonus_pts;
            let base_pts = run.score_breakdown.base_total_pts;
            let max_sk = ex.map(|x| x.max_possible_skill_pts).unwrap_or(0.0);

            totals.placement_pts += pl_only;
            totals.win_margin_pts += win_m;
            totals.std_time_pts += st_pts;
            totals.skill_activation_pts += sk_pts;
            totals.max_possible_skill_pts += max_sk;
            totals.good_positioning_pts += gp_pts;
            totals.start_and_time_pts += start_only;
            totals.ace_bonus_pts += ace_pts;
            totals.base_total_pts += base_pts;
            totals.total_skills += run.skill_count;
            totals.dead_skills += run.dead_skill_count;
            totals.expected_procs += run.score_breakdown.expected_skill_procs;
            if sel_ev.has_clash[cat_i][sl_i] {
                totals.style_clashes += 1;
            }

            runners_out.push(CurrentRunnerTelemetry {
                slot_key: run.slot_key.clone(),
                slot_index: run.slot_index,
                is_ace: run.is_ace,
                card_id: run.card_id,
                chara_id: run.chara_id,
                name: run.name.clone(),
                scenario_id: ex.map(|x| x.scenario_id).unwrap_or(0),
                rarity: ex.map(|x| x.rarity).unwrap_or(3),
                style_id: run.style_id,
                style_name: run.style_name.clone(),
                speed: run.speed,
                stamina: run.stamina,
                power: run.power,
                guts: run.guts,
                wit: run.wiz,
                surface_apt: run.surface_apt.clone(),
                distance_apt: run.distance_apt.clone(),
                style_apt: run.style_apt.clone(),
                raw_rank_score: run.rank_score,
                effective_team_rating: ex.map(|x| x.effective_team_rating).unwrap_or(run.rank_score),
                race_strength: round2(ex.map(|x| x.race_strength).unwrap_or(0.0)),
                stamina_survival_ratio: ex.map(|x| x.stamina_survival_ratio).unwrap_or(1.0),
                stamina_deficit_ratio: ex.map(|x| x.stamina_deficit_ratio).unwrap_or(0.0),
                has_concentration: ex.map(|x| x.has_concentration).unwrap_or(false),
                has_style_clash: sel_ev.has_clash[cat_i][sl_i],
                placement_pts: pl_only,
                win_margin_pts: win_m,
                std_time_pts: st_pts,
                good_positioning_pts: gp_pts,
                start_and_time_pts: start_only,
                skill_activation_pts: sk_pts,
                max_possible_skill_pts: max_sk,
                ace_bonus_pts: ace_pts,
                base_total_pts: base_pts,
                avg_multiplied_pts: sel_ev.runner_avg[cat_i][sl_i].round(),
                peak_multiplied_pts: sel_ev.runner_peak[cat_i][sl_i].round(),
                runner_sigma: sel_ev.runner_sigma[cat_i][sl_i].round(),
                skill_var: ex.map(|x| x.skill_var.round()).unwrap_or(0.0),
                placement_var: outcome.runner_placement_var[sl_i].round(),
                wit_proc_pct: run.score_breakdown.projected_wit_proc_pct,
                expected_skill_procs: round2(run.score_breakdown.expected_skill_procs),
                skill_count: run.skill_count,
                dead_skill_count: run.dead_skill_count,
                warnings: run.warnings.clone(),
                skills: ex.map(|x| x.skills.clone()).unwrap_or_default(),
            });
        }

        cat_telemetry.push(CurrentCategoryTelemetry {
            category_index: cat.category_index,
            category_id: cat.category_id.clone(),
            avg_category_score: sel_ev.cat_avg[cat_i].round(),
            peak_category_score: sel_ev.cat_peak[cat_i].round(),
            category_team_bonus_pts: sel_ev.cat_bonus_peak[cat_i].round(),
            win_prob_pct: (outcome.p_win * 100.0).round() as i32,
            sweep_bonus_base: outcome.sweep_bonus_base,
            cat_placement_std_var: outcome.cat_placement_std_var.round(),
            sweep_bonus_var: outcome.sweep_bonus_var.round(),
            runners: runners_out,
        });
    }

    totals.effective_skill_proc_ratio = if totals.max_possible_skill_pts > 0.0 {
        round4(totals.skill_activation_pts / totals.max_possible_skill_pts)
    } else {
        0.0
    };
    totals.expected_procs = round2(totals.expected_procs);

    let plan_cats: Vec<PlanCategoryCompactExport> = plan
        .categories
        .iter()
        .map(|cp| PlanCategoryCompactExport {
            category_index: cp.category_index,
            category_id: cp.category_id.clone(),
            recommended_scenario_short: cp.recommended_scenario_short.clone(),
            win_prob_pct: cp.win_prob_pct,
            avg_category_score: cp.avg_category_score,
            total_category_score: cp.total_category_score,
            runners: cp
                .runners
                .iter()
                .map(|r| PlanRunnerCompactExport {
                    slot_key: r.slot_key.clone(),
                    is_ace: r.is_ace,
                    card_id: r.card_id,
                    chara_id: r.chara_id,
                    name: r.name.clone(),
                    style_id: r.style_id,
                    style_name: r.style_name.clone(),
                    scenario_short: r.scenario_short_name.clone(),
                    deck_pattern: r.deck.deck_pattern.clone(),
                    speed: r.projected_stats.get("Speed").copied().unwrap_or(0),
                    stamina: r.projected_stats.get("Stamina").copied().unwrap_or(0),
                    power: r.projected_stats.get("Power").copied().unwrap_or(0),
                    guts: r.projected_stats.get("Guts").copied().unwrap_or(0),
                    wit: r.projected_stats.get("Wit").copied().unwrap_or(0),
                    sp_budget: r.score_breakdown.estimated_sp_budget,
                    projected_rank_score: r.projected_rank_score,
                    expected_tt_score: r.expected_tt_score,
                    skill_activation_pts: r.score_breakdown.skill_activation_pts,
                    expected_skill_procs: round2(r.score_breakdown.expected_skill_procs),
                })
                .collect(),
        })
        .collect();

    CalibrationLogReport {
        schema_version: "1.0".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at: chrono::Local::now().to_rfc3339(),
        master_db_loaded: master.is_loaded,
        latest_scenario_id: plan.latest_scenario_id,
        latest_scenario_name: plan.latest_scenario_name.clone(),
        scenario_mode: plan.scenario_mode.clone(),
        user_feedback: feedback.clone(),
        model_constants: ModelConstantsSummary {
            top_opp_factor: TOP_OPPONENT_RATING_FACTOR,
            mid_opp_factor: AVG_OPPONENT_RATING_FACTOR,
            bottom_opp_factor: BOTTOM_OPPONENT_RATING_FACTOR,
            weekly_high_score_z: WEEKLY_HIGH_SCORE_Z,
            top_opp_roll_sigma_factor: TOP_OPP_ROLL_SIGMA_FACTOR,
            mid_opp_roll_sigma_factor: MID_OPP_ROLL_SIGMA_FACTOR,
        },
        account_summary: AccountSummaryExport {
            owned_cards_count: account.owned_cards.len(),
            owned_supports_count: account.owned_supports.len(),
            veterans_count: account.veterans.len(),
            following_friends_count: account.following_friends.len(),
            last_dump_time: account.last_dump_time.clone(),
            support_bonus_pct: plan.support_bonus_pct,
            support_level_histogram: hist,
            top_15_unique_veteran_raw_rating_sum: top_15_sum,
        },
        predicted_current_team: PredictedCurrentTeamExport {
            team_rating_effective: plan.current_team_rating,
            team_rating_raw_sum: raw_rank_sum,
            team_rank: plan.current_team_rank.clone(),
            support_bonus_pct: plan.support_bonus_pct,
            chosen_opp_bonus_pct: plan.current_opponent_bonus_pct,
            chosen_team_multiplier: plan.current_team_multiplier,
            predicted_avg_score: plan.current_avg_tt_score,
            predicted_weekly_peak_score: plan.current_team_tt_score,
            base_score_sum: plan.current_base_score,
            difficulty_scenarios: diff_summaries,
            deltas_vs_user_feedback: FeedbackDeltaSummary {
                selected_difficulty: sel_label,
                model_avg,
                model_peak,
                model_sigma,
                avg_delta,
                avg_delta_pct,
                high_vs_peak_delta,
                high_vs_peak_delta_pct,
                low_vs_avg_minus_1_5_sigma,
            },
            totals_breakdown: totals,
            categories: cat_telemetry,
        },
        predicted_optimal_plan: PredictedOptimalPlanExport {
            planned_team_rating: plan.planned_team_rating,
            planned_team_rank: plan.planned_team_rank.clone(),
            expected_avg_tt_score: plan.expected_avg_tt_score,
            total_expected_tt_score: plan.total_expected_tt_score,
            opponent_bonus_pct: plan.opponent_bonus_pct,
            win_streak_bonus_pct: plan.win_streak_bonus_pct,
            team_score_multiplier: plan.team_score_multiplier,
            any_previous_scenario_better: plan.any_previous_scenario_better,
            categories: plan_cats,
        },
    }
}

pub fn serialize_calibration_report(report: &CalibrationLogReport) -> Result<String, String> {
    serde_json::to_string_pretty(report).map_err(|e| e.to_string())
}

/// Helper used for quick deterministic ID set lookup if needed.
#[allow(dead_code)]
fn _unique_chara_ids(account: &AccountData) -> usize {
    let ids: HashSet<i32> = account.veterans.iter().map(|v| v.chara_id).collect();
    ids.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_score_input_handles_spaces_commas_and_invalid() {
        assert_eq!(parse_score_input("1 005 000"), Some(1_005_000));
        assert_eq!(parse_score_input("1,064,229"), Some(1_064_229));
        assert_eq!(parse_score_input("990_000"), Some(990_000));
        assert_eq!(parse_score_input("  "), None);
        assert_eq!(parse_score_input("0"), None);
        assert_eq!(parse_score_input("abc"), None);
    }

    #[test]
    fn calibration_report_serializes_all_three_difficulties_and_deltas() {
        let master = MasterData::default();
        let mut account = AccountData {
            is_loaded: true,
            last_dump_time: "2026-12-10 18:00:00".into(),
            ..Default::default()
        };

        let mut plan = TeamTrialsPlan {
            support_bonus_pct: 21.44,
            current_team_rating: 315_000,
            current_team_rank: "UG3".into(),
            current_avg_tt_score: 993_000.0,
            current_team_tt_score: 1_071_000.0,
            current_opponent_bonus_pct: 167.0,
            current_team_multiplier: 2.89,
            ..Default::default()
        };

        for cat_idx in 0..5 {
            let mut runners = Vec::new();
            for sl in 0..3 {
                let tid = ((cat_idx * 3 + sl) + 1) as i64;
                account.veterans.push(TrainedChara {
                    trained_chara_id: tid,
                    card_id: 100101 + sl as i32,
                    chara_id: 1001 + (cat_idx * 3 + sl) as i32,
                    name: format!("Runner {}", tid),
                    rank_score: 21_000,
                    speed: 1400,
                    stamina: 680,
                    power: 1150,
                    guts: 620,
                    wiz: 1120,
                    proper_turf: 7,
                    proper_dirt: 7,
                    proper_short: 7,
                    proper_mile: 7,
                    proper_medium: 7,
                    proper_long: 7,
                    proper_front: 7,
                    proper_pace: 7,
                    proper_late: 7,
                    proper_end: 7,
                    skill_ids: vec![20012],
                    ..Default::default()
                });
                runners.push(CurrentRunnerEntry {
                    slot_key: format!("{}_{}", CATEGORY_IDS[cat_idx], sl),
                    category_index: cat_idx,
                    slot_index: sl,
                    is_ace: sl == 0,
                    trained_chara_id: tid,
                    card_id: 100101 + sl as i32,
                    chara_id: 1001 + (cat_idx * 3 + sl) as i32,
                    name: format!("Runner {}", tid),
                    rank_score: 21_000,
                    speed: 1400,
                    stamina: 680,
                    power: 1150,
                    guts: 620,
                    wiz: 1120,
                    style_id: (sl + 1) as i32,
                    style_name: style_name_en((sl + 1) as i32).into(),
                    surface_apt: "A".into(),
                    distance_apt: "A".into(),
                    style_apt: "A".into(),
                    skill_count: 1,
                    dead_skill_count: 0,
                    score_breakdown: TtScoreBreakdown {
                        skill_activation_pts: 11_000.0,
                        good_positioning_pts: 1300.0,
                        start_and_time_pts: 1400.0,
                        base_total_pts: 20_000.0,
                        projected_wit_proc_pct: 92,
                        expected_skill_procs: 10.5,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
            plan.current_team.categories.push(CategoryPlanLite {
                category_index: cat_idx,
                category_id: CATEGORY_IDS[cat_idx].into(),
                runners,
                ..Default::default()
            });
        }

        let fb = CalibrationFeedback {
            tt_class: 6,
            opponent_difficulty: "top".into(),
            uses_parfait: "sometimes".into(),
            raw_score_low: "940000".into(),
            raw_score_avg: "1005000".into(),
            raw_score_high: "1064229".into(),
            actual_score_low: Some(940_000),
            actual_score_avg: Some(1_005_000),
            actual_score_high: Some(1_064_229),
            notes: "Class 6 live test".into(),
        };

        let report = build_calibration_report(&master, &account, &plan, &fb);
        assert_eq!(report.predicted_current_team.difficulty_scenarios.len(), 3);
        let diffs: Vec<&str> = report
            .predicted_current_team
            .difficulty_scenarios
            .iter()
            .map(|d| d.difficulty.as_str())
            .collect();
        assert_eq!(diffs, vec!["top", "middle", "bottom"]);
        assert!(report.predicted_current_team.deltas_vs_user_feedback.avg_delta.is_some());
        assert!(report.predicted_current_team.deltas_vs_user_feedback.high_vs_peak_delta.is_some());

        let json = serialize_calibration_report(&report).expect("must serialize calibration JSON");
        assert!(json.contains("\"difficulty_scenarios\""));
        assert!(json.contains("\"deltas_vs_user_feedback\""));
        assert!(!json.contains("uma_moe_api_key"));
    }
}
