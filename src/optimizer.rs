use crate::affinity::AffinityCalculator;
use crate::deck_opt::{build_populated_deck_card_entry, compute_card_intrinsic_score, BaseDeckPool, SupportDeckOptimizer};
use crate::friend_audit::analyze_friends;
use crate::i18n;
use crate::master_db::compute_support_effects;
use crate::models::*;
use crate::parent_opt::{
    build_parent_plan, estimate_parent_pair_dist_s_prob, get_pink_distance_factor_name,
    get_pink_surface_factor_name, required_stars_for_aptitude,
};
use crate::score_engine::{
    apply_race_outcome_to_breakdown, compute_account_support_bonus_pct, compute_additive_multiplier,
    compute_course_pool_stamina_survival, compute_marginal_rank_value, compute_opponent_bonus_pct_scaled,
    compute_positioning_and_start_stats, compute_runner_race_strength, compute_runner_score,
    compute_skill_activation_variance, compute_total_team_multiplier, estimate_pool_required_stamina,
    estimate_runner_rank_score, evaluate_team_15_weekly_peak, SlotRunnerSummary,
    DEFAULT_WIN_STREAK_PCT, TOP_OPPONENT_RATING_FACTOR, WEEKLY_HIGH_SCORE_Z,
};
use crate::skill_desc::populate_skill_item;
use crate::skill_eval::{
    deck_hint_availability_prob, evaluate_skill, evaluate_skill_default, expected_skill_sp_cost,
    solve_mckp_skills, MckpCandidate, SkillEvaluation,
};
use crate::training_sim::{parse_blue_sparks, simulate_career_mc, SimCard};
use chrono::Local;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, Debug, Default)]
pub struct OptProgress {
    pub fraction: f32,
    pub stage: String,
    pub detail: String,
}

#[derive(Clone)]
struct CandidateEval {
    card: OwnedCard,
    #[allow(dead_code)]
    category_index: usize,
    style_id: i32,
    score: f64,
    race_strength: f64,
    projected_rank_score: i32,
    surf_apt: i32,
    dist_apt: i32,
    dist_s_prob: f64,
    st_apt: i32,
    proj_spd: i32,
    proj_wit: i32,
    skill_pts: f64,
    skill_var: f64,
    has_concentration: bool,
    inheritance_tax: f64,
    unique_name: String,
    awakening_notes: Vec<String>,
}

impl CandidateEval {
    fn to_slot_summary(&self) -> SlotRunnerSummary {
        SlotRunnerSummary {
            style_id: self.style_id,
            race_strength: self.race_strength,
            rank_score: self.projected_rank_score,
            surf_apt: self.surf_apt,
            dist_apt: self.dist_apt,
            dist_s_prob: self.dist_s_prob,
            st_apt: self.st_apt,
            speed: self.proj_spd,
            wit: self.proj_wit,
            skill_pts: self.skill_pts,
            skill_var: self.skill_var,
            has_concentration: self.has_concentration,
            extra_penalty_base: self.inheritance_tax,
        }
    }
}

#[derive(Clone)]
struct ScenarioBuildEval {
    scenario: MasterScenario,
    deck: SupportDeckPlan,
    stats: HashMap<String, i32>,
    rec_skills: Vec<RecommendedSkillItem>,
    eval_list: Vec<SkillEvaluation>,
    has_concentration: bool,
    budget_count: i32,
    projected_rank_score: i32,
    race_strength: f64,
    breakdown: TtScoreBreakdown,
}

#[derive(Clone)]
struct VetEval<'a> {
    vet: &'a TrainedChara,
    style_id: i32,
    score: f64,
    breakdown: TtScoreBreakdown,
    has_concentration: bool,
    race_strength: f64,
    surf_apt: i32,
    dist_apt: i32,
    st_apt: i32,
    skill_var: f64,
    warnings: String,
}

impl<'a> VetEval<'a> {
    fn to_slot_summary(&self) -> SlotRunnerSummary {
        SlotRunnerSummary {
            style_id: self.style_id,
            race_strength: self.race_strength,
            rank_score: self.vet.rank_score,
            surf_apt: self.surf_apt,
            dist_apt: self.dist_apt,
            dist_s_prob: if self.dist_apt >= 8 { 1.0 } else { 0.0 },
            st_apt: self.st_apt,
            speed: self.vet.speed,
            wit: self.vet.wiz,
            skill_pts: self.breakdown.skill_activation_pts,
            skill_var: self.skill_var,
            has_concentration: self.has_concentration,
            extra_penalty_base: 0.0,
        }
    }
}

pub fn build_optimal_plan(
    master: &MasterData,
    affinity: &mut AffinityCalculator,
    account: &AccountData,
    config: &AppConfig,
    uma_moe_cache_by_slot: &HashMap<String, Vec<UmaMoeCandidate>>,
) -> TeamTrialsPlan {
    let _ = affinity;
    let cancel = AtomicBool::new(false);
    build_optimal_plan_with_progress(master, account, config, uma_moe_cache_by_slot, &cancel, |_| {})
        .unwrap_or_default()
}

pub fn build_optimal_plan_with_progress<F>(
    master: &MasterData,
    account: &AccountData,
    config: &AppConfig,
    uma_moe_cache_by_slot: &HashMap<String, Vec<UmaMoeCandidate>>,
    cancel: &AtomicBool,
    on_progress: F,
) -> Option<TeamTrialsPlan>
where
    F: Fn(OptProgress) + Sync,
{
    let mut plan = TeamTrialsPlan {
        generated_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        ..Default::default()
    };

    if !account.is_loaded || account.owned_cards.is_empty() {
        plan.warnings.push(i18n::t("opt.warn_no_umadump"));
        return Some(plan);
    }
    if !master.is_loaded {
        plan.warnings.push(i18n::t("opt.warn_no_master"));
    }

    let (support_bonus_pct, _) = compute_account_support_bonus_pct(master, account);
    plan.support_bonus_pct = support_bonus_pct;

    let mut scen_mode = config.scenario_mode.trim().to_string();
    if scen_mode.is_empty() {
        scen_mode = "auto".to_string();
    }
    let mut forced_scenario_id = 0;
    if scen_mode != "auto" {
        if let Ok(parsed) = scen_mode.parse::<i32>() {
            if master.scenarios.contains_key(&parsed) {
                forced_scenario_id = parsed;
            } else {
                scen_mode = "auto".to_string();
            }
        } else {
            scen_mode = "auto".to_string();
        }
    }
    plan.scenario_mode = scen_mode;
    let latest_scen = master.get_scenario(master.latest_scenario_id).cloned().unwrap_or_else(|| MasterScenario {
        scenario_id: 5,
        short_name: "Grand Masters".to_string(),
        name: "Grand Masters".to_string(),
        is_latest: true,
        cap_speed: 1500,
        cap_stamina: 1400,
        cap_power: 1500,
        cap_guts: 1300,
        cap_wit: 1300,
        ..Default::default()
    });
    plan.latest_scenario_id = latest_scen.scenario_id;
    plan.latest_scenario_name = latest_scen.short_name.clone();

    let mut scen_list: Vec<&MasterScenario> = master.scenarios.values().collect();
    scen_list.sort_by(|a, b| b.sort_id.cmp(&a.sort_id).then_with(|| b.scenario_id.cmp(&a.scenario_id)));
    let mut all_scenarios: Vec<i32> = Vec::new();
    for s in scen_list {
        if !all_scenarios.contains(&s.scenario_id) {
            all_scenarios.push(s.scenario_id);
        }
    }
    if all_scenarios.is_empty() {
        all_scenarios = vec![5, 3, 4, 2, 1];
    }
    let search_scenarios: Vec<i32> = if forced_scenario_id > 0 {
        vec![forced_scenario_id]
    } else {
        all_scenarios.iter().take(3).copied().collect()
    };

    let excluded: HashSet<i32> = config.excluded_chara_ids.iter().copied().collect();
    let pinned = &config.pinned_slots;
    let max_owned_pink = compute_max_owned_pink(account);
    let est_team_rating: i32 = {
        let mut best_by_chara: HashMap<i32, i32> = HashMap::new();
        for v in &account.veterans {
            best_by_chara
                .entry(v.chara_id)
                .and_modify(|r| {
                    if v.rank_score > *r {
                        *r = v.rank_score;
                    }
                })
                .or_insert(v.rank_score);
        }
        let mut ranks: Vec<i32> = best_by_chara.into_values().collect();
        ranks.sort_unstable_by(|a, b| b.cmp(a));
        ranks.into_iter().take(15).sum::<i32>().max(280_000)
    };
    let est_opp_pct = compute_opponent_bonus_pct_scaled(est_team_rating, TOP_OPPONENT_RATING_FACTOR);
    let est_team_mult = compute_total_team_multiplier(support_bonus_pct, est_opp_pct, DEFAULT_WIN_STREAK_PCT);
    let marginal_rank_w = compute_marginal_rank_value(est_team_rating, support_bonus_pct, 15_500.0, 3800.0);

    let eligible_cards: Vec<&OwnedCard> = account
        .owned_cards
        .iter()
        .filter(|oc| !excluded.contains(&oc.chara_id) && oc.master.is_some())
        .collect();
    let total_cards = eligible_cards.len().max(1);

    on_progress(OptProgress {
        fraction: 0.03,
        stage: i18n::t("opt.prog.decks"),
        detail: format!("0/{}", total_cards),
    });

    // Multi-threaded trainee + zero-preset deck search across CPU cores
    let next_idx = AtomicUsize::new(0);
    let done_cnt = AtomicUsize::new(0);
    let num_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4)
        .min(total_cards);

    let per_thread_evals: Vec<Vec<CandidateEval>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(num_threads);
        for _ in 0..num_threads {
            handles.push(scope.spawn(|| {
                let mut local_aff = AffinityCalculator::new(master);
                let mut deck_opt = SupportDeckOptimizer::new(master);
                deck_opt.set_marginal_rank_weight(marginal_rank_w);
                let mut deck_cache: HashMap<i64, SupportDeckPlan> = HashMap::new();
                let mut deck_pool_cache: HashMap<i64, BaseDeckPool> = HashMap::new();
                let mut p1_cache: HashMap<i64, Option<LocalParentOption>> = HashMap::new();
                let mut results = Vec::new();

                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= eligible_cards.len() {
                        break;
                    }
                    let oc = eligible_cards[idx];
                    let mc = oc.master.as_ref().unwrap();
                    for cat in 0..5 {
                        let surf_apt = mc.get_surface_aptitude(cat);
                        let dist_apt = mc.get_distance_aptitude(cat);
                        let min_apt = if config.allow_aptitude_upgrade { 5 } else { 7 };
                        if surf_apt < min_apt || dist_apt < min_apt {
                            continue;
                        }
                        let surf_name = get_pink_surface_factor_name(cat);
                        let dist_name = get_pink_distance_factor_name(cat);
                        let need_surf = required_stars_for_aptitude(surf_apt, 7);
                        let need_dist = required_stars_for_aptitude(dist_apt, 7);
                        if need_surf > 9 + max_owned_pink.get(surf_name).copied().unwrap_or(0) {
                            continue;
                        }
                        if need_dist > 9 + max_owned_pink.get(dist_name).copied().unwrap_or(0) {
                            continue;
                        }
                        for &st in &STYLE_IDS {
                            let st_apt = mc.get_style_aptitude(st);
                            if st_apt < if config.allow_aptitude_upgrade { 5 } else { 6 } {
                                continue;
                            }
                            if cancel.load(Ordering::Relaxed) {
                                break;
                            }
                            let ev = evaluate_card_for_slot(
                                master,
                                &mut local_aff,
                                &deck_opt,
                                oc,
                                cat,
                                st,
                                account,
                                &mut deck_cache,
                                &mut deck_pool_cache,
                                &mut p1_cache,
                                est_team_mult,
                                marginal_rank_w,
                                &search_scenarios,
                            );
                            results.push(ev);
                        }
                    }

                    let done = done_cnt.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(OptProgress {
                        fraction: 0.04 + 0.68 * (done as f32 / total_cards as f32),
                        stage: i18n::t("opt.prog.decks"),
                        detail: format!("{}/{} · {}", done, total_cards, oc.name),
                    });
                }
                results
            }));
        }

        let mut collected = Vec::with_capacity(num_threads);
        for h in handles {
            collected.push(h.join().unwrap_or_default());
        }
        collected
    });

    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    let mut pool: [[Vec<CandidateEval>; 5]; 5] = Default::default();
    for vec_ev in per_thread_evals {
        for ev in vec_ev {
            pool[ev.category_index][ev.style_id as usize].push(ev);
        }
    }

    on_progress(OptProgress {
        fraction: 0.74,
        stage: i18n::t("opt.prog.assign"),
        detail: "15 slots".to_string(),
    });

    let assigned = solve_global_assignment(
        &pool,
        pinned,
        &config.style_overrides,
        config.prefer_style_diversity,
        support_bonus_pct,
    );

    let mut deck_opt = SupportDeckOptimizer::new(master);
    deck_opt.set_marginal_rank_weight(marginal_rank_w);
    let mut affinity = AffinityCalculator::new(master);
    let mut deck_pool_cache: HashMap<i64, BaseDeckPool> = HashMap::new();
    let mut any_prev_better = false;
    let mut per_cat_runner_strengths: Vec<Vec<f64>> = Vec::with_capacity(5);
    let mut per_cat_dist_apts: Vec<Vec<i32>> = Vec::with_capacity(5);
    let mut per_cat_dist_s_probs: Vec<Vec<f64>> = Vec::with_capacity(5);
    let mut per_cat_eval_lists: Vec<Vec<(Vec<SkillEvaluation>, bool)>> = Vec::with_capacity(5);
    let mut per_cat_style_clash: Vec<Vec<bool>> = Vec::with_capacity(5);

    let mut slot_done = 0_usize;
    for cat in 0..5 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut cp = CategoryPlan {
            category_index: cat,
            category_id: CATEGORY_IDS[cat].to_string(),
            category_name_ru: i18n::category_name(cat),
            category_name_en: CATEGORY_NAMES_EN[cat].to_string(),
            latest_scenario_short: latest_scen.short_name.clone(),
            ..Default::default()
        };

        let mut eff_styles = [1_i32; 3];
        let mut style_counts: HashMap<i32, i32> = HashMap::new();
        for slot in 0..3 {
            if let Some(ce) = &assigned[cat][slot] {
                let slot_key = format!("{}_{}", cp.category_id, slot);
                let eff_st_id = config
                    .style_overrides
                    .get(&slot_key)
                    .copied()
                    .filter(|s| (1..=4).contains(s))
                    .unwrap_or(ce.style_id);
                eff_styles[slot] = eff_st_id;
                *style_counts.entry(eff_st_id).or_insert(0) += 1;
            }
        }

        let mut cat_runners: Vec<RunnerPlan> = Vec::new();
        let mut per_runner_scen_evals: HashMap<i32, Vec<ScenarioBuildEval>> = HashMap::new();

        for slot in 0..3 {
            let Some(ce) = &assigned[cat][slot] else { continue };
            let eff_style = eff_styles[slot];
            slot_done += 1;
            on_progress(OptProgress {
                fraction: 0.76 + 0.14 * (slot_done as f32 / 15.0),
                stage: i18n::t("opt.prog.scenarios"),
                detail: format!("{}/15 · {}", slot_done, ce.card.name),
            });

            let slot_key = format!("{}_{}", cp.category_id, slot);
            let sel_p1 = config.selected_local_parent1.get(&slot_key).copied().unwrap_or(0);
            let sel_p2 = config.selected_rental_parent2.get(&slot_key).map(|s| s.as_str());
            let cached_moe = uma_moe_cache_by_slot.get(&slot_key).map(|v| v.as_slice());

            let mc = ce.card.master.as_ref().unwrap();
            let parents = build_parent_plan(master, &mut affinity, mc, account, cat, eff_style, sel_p1, cached_moe, sel_p2);
            let (p_dist_s, comb_aff) = estimate_parent_pair_dist_s_prob(mc, &parents, cat);
            let has_clash = style_counts.get(&eff_style).copied().unwrap_or(0) > 1;

            let base_surf = mc.get_surface_aptitude(cat);
            let base_dist = mc.get_distance_aptitude(cat);
            let base_st = mc.get_style_aptitude(eff_style);
            let eff_surf = base_surf.max(7);
            let eff_dist = base_dist.max(7);
            let eff_st = base_st.max(7);

            let mut evals_by_scen: Vec<ScenarioBuildEval> = Vec::new();
            let mut chosen_idx: Option<usize> = None;
            let mut latest_idx: Option<usize> = None;

            for &sid in &all_scenarios {
                let Some(sc_obj) = master.scenarios.get(&sid).cloned() else { continue };
                let deck = deck_opt.build_best_deck_with_mode(
                    Some(mc),
                    ce.card.rarity,
                    account,
                    cat,
                    eff_style,
                    Some(&sc_obj),
                    Some(&mut deck_pool_cache),
                    true,
                    true,
                );
                let (proj_stats, sp_budget) = simulate_with_parents(
                    master,
                    Some(mc),
                    ce.card.rarity,
                    &deck,
                    parents.parent_1.as_ref(),
                    parents.selected_rental_parent_2.as_ref(),
                    cat,
                    eff_style,
                    Some(&sc_obj),
                    comb_aff,
                    48,
                );
                let proj_wit = proj_stats.get("Wit").copied().unwrap_or(900);
                let rec_skills = build_recommended_skills(master, ce, &deck, &parents, cat, eff_style, proj_wit);
                let budget = ((sp_budget as f64) / 168.0).round() as i32;
                let eval_list = evaluate_sp_budgeted_skills(master, &rec_skills, sp_budget, &deck, cat, eff_style, &proj_stats, ce.card.rarity);
                let has_conc = has_concentration_skill(&eval_list);
                let pool = &master.track_pools[cat.min(4)];

                let mut bd = compute_runner_score(
                    pool,
                    cat,
                    eff_style,
                    eff_surf,
                    eff_dist,
                    p_dist_s,
                    eff_st,
                    proj_stats["Speed"],
                    proj_stats["Stamina"],
                    proj_stats["Power"],
                    proj_stats["Guts"],
                    proj_wit,
                    &eval_list,
                    has_conc,
                    has_clash,
                    false,
                    est_team_mult,
                    0.0,
                    0.0,
                );
                bd.estimated_sp_budget = sp_budget;
                bd.support_bonus_pct_real = support_bonus_pct;

                let mut rec_hp_pct = 0.0;
                let mut race_perf = 0.0;
                for se in &eval_list {
                    if se.is_compatible {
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
                }
                let race_strength = compute_runner_race_strength(
                    pool,
                    cat,
                    eff_style,
                    eff_surf,
                    eff_dist,
                    p_dist_s,
                    eff_st,
                    proj_stats["Speed"],
                    proj_stats["Stamina"],
                    proj_stats["Power"],
                    proj_stats["Guts"],
                    proj_wit,
                    rec_hp_pct,
                    race_perf,
                );
                let proj_rank = estimate_runner_rank_score(
                    master,
                    &proj_stats,
                    &eval_list,
                    ce.card.rarity,
                    if ce.card.rarity >= 3 { 6 } else { 5 },
                );

                let my_idx = evals_by_scen.len();
                if sc_obj.is_latest {
                    latest_idx = Some(my_idx);
                }
                if forced_scenario_id > 0 {
                    if sid == forced_scenario_id {
                        chosen_idx = Some(my_idx);
                    }
                } else if chosen_idx.is_none()
                    || bd.multiplied_total_pts > evals_by_scen[chosen_idx.unwrap()].breakdown.multiplied_total_pts
                {
                    chosen_idx = Some(my_idx);
                }

                evals_by_scen.push(ScenarioBuildEval {
                    scenario: sc_obj,
                    deck,
                    stats: proj_stats,
                    rec_skills,
                    eval_list,
                    has_concentration: has_conc,
                    budget_count: budget,
                    projected_rank_score: proj_rank,
                    race_strength,
                    breakdown: bd,
                });
            }

            let chosen = &evals_by_scen[chosen_idx.unwrap_or(0)];
            let win_scen = &chosen.scenario;
            let win_deck = &chosen.deck;
            let win_stats = &chosen.stats;
            let win_wit = win_stats["Wit"];

            let latest_pts = latest_idx
                .map(|li| evals_by_scen[li].breakdown.multiplied_total_pts)
                .unwrap_or(chosen.breakdown.multiplied_total_pts);
            let diff_vs_latest = (chosen.breakdown.multiplied_total_pts - latest_pts).round();

            let u_sk_icon = master.skills.get(&mc.unique_skill_id).map(|s| s.icon_id).unwrap_or(0);
            let u_eval = evaluate_skill(master, mc.unique_skill_id, cat, eff_style, win_wit, ce.card.rarity, ce.card.rarity.max(3));

            let mut parents_final = parents;
            if !win_deck.recommended_blue_sparks.is_empty() {
                parents_final.ideal_parent_2.needed_blue_priority = win_deck.recommended_blue_sparks.clone();
            }

            let rp = RunnerPlan {
                slot_key: slot_key.clone(),
                category_index: cat,
                category_name: cp.category_name_ru.clone(),
                slot_index: slot,
                is_pinned: pinned.get(&slot_key).copied() == Some(ce.card.card_id),
                card_id: ce.card.card_id,
                chara_id: ce.card.chara_id,
                name: ce.card.name.clone(),
                chara_name: ce.card.chara_name.clone(),
                rarity: ce.card.rarity,
                talent_level: ce.card.talent_level,
                style_id: eff_style,
                style_name: style_name_en(eff_style).to_string(),
                surface_apt: aptitude_letter(base_surf).to_string(),
                distance_apt: aptitude_letter(base_dist).to_string(),
                style_apt: aptitude_letter(base_st).to_string(),
                growth_summary: format_growth(mc),
                unique_skill_id: mc.unique_skill_id,
                unique_skill_icon_id: u_sk_icon,
                unique_skill_name: ce.unique_name.clone(),
                unique_reliability: (u_eval.effective_proc_prob * 100.0).round(),
                awakening_notes: ce.awakening_notes.clone(),
                awakening_unlock_items: build_locked_awakening_items(master, &ce.card, cat, eff_style, win_wit),
                deck: win_deck.clone(),
                parents: parents_final,
                all_aptitudes: build_all_aptitudes(mc),
                target_stats: build_target_stats(cat, win_scen),
                projected_stats: win_stats.clone(),
                target_skills: collect_target_skills(master, ce, win_deck, cat, eff_style),
                recommended_skills: chosen.rec_skills.clone(),
                score_breakdown: chosen.breakdown.clone(),
                expected_tt_score: chosen.breakdown.multiplied_total_pts,
                projected_rank_score: chosen.projected_rank_score,
                build_notes: build_runner_notes(&ce.card, cat, &ce.awakening_notes),
                scenario_id: win_scen.scenario_id,
                scenario_name: win_scen.name.clone(),
                scenario_short_name: win_scen.short_name.clone(),
                is_previous_scenario: !win_scen.is_latest,
                scenario_diff_vs_latest: diff_vs_latest,
                scenario_reason: build_scenario_reason(cat, win_scen, win_deck, diff_vs_latest),
                scenario_caps: build_scenario_caps_dict(win_scen),
                ..Default::default()
            };

            per_runner_scen_evals.insert(ce.card.card_id, evals_by_scen);
            cat_runners.push(rp);
        }

        let any_slot_locked = (0..3).any(|s| {
            let k = format!("{}_{}", cp.category_id, s);
            pinned.contains_key(&k) || config.style_overrides.contains_key(&k)
        });
        if !any_slot_locked && cat_runners.len() > 1 {
            cat_runners.sort_by(|a, b| b.expected_tt_score.total_cmp(&a.expected_tt_score));
            for (s, rn) in cat_runners.iter_mut().enumerate() {
                rn.slot_index = s;
                rn.slot_key = format!("{}_{}", cp.category_id, s);
            }
        }

        let mut strengths = Vec::with_capacity(3);
        let mut dist_apts = Vec::with_capacity(3);
        let mut dist_s_probs = Vec::with_capacity(3);
        let mut evals_cat = Vec::with_capacity(3);
        let mut clashes_cat = Vec::with_capacity(3);

        for (s, rp) in cat_runners.iter_mut().enumerate() {
            rp.is_ace = s == 0;
            let has_clash = style_counts.get(&rp.style_id).copied().unwrap_or(0) > 1;
            clashes_cat.push(has_clash);
            dist_apts.push(
                master
                    .cards
                    .get(&rp.card_id)
                    .map(|m| m.get_distance_aptitude(cat).max(7))
                    .unwrap_or(7),
            );
            dist_s_probs.push((rp.parents.dist_s_prob_pct as f64) / 100.0);

            if let Some(evals_by_scen) = per_runner_scen_evals.get_mut(&rp.card_id) {
                let win_eval = evals_by_scen
                    .iter()
                    .find(|sb| sb.scenario.scenario_id == rp.scenario_id)
                    .unwrap_or(&evals_by_scen[0]);
                strengths.push(win_eval.race_strength);
                evals_cat.push((win_eval.eval_list.clone(), win_eval.has_concentration));

                if rp.is_ace {
                    rp.score_breakdown.ace_bonus_pts = (rp.score_breakdown.base_total_pts * 0.10).round();
                    let ace_mult = compute_additive_multiplier(est_team_mult, true);
                    rp.score_breakdown.multiplied_total_pts = (rp.score_breakdown.base_total_pts * ace_mult).round();
                    rp.expected_tt_score = rp.score_breakdown.multiplied_total_pts;
                    for sb in evals_by_scen.iter_mut() {
                        sb.breakdown.ace_bonus_pts = (sb.breakdown.base_total_pts * 0.10).round();
                        sb.breakdown.multiplied_total_pts = (sb.breakdown.base_total_pts * ace_mult).round();
                    }
                }
                let lat_score = evals_by_scen
                    .iter()
                    .find(|sb| sb.scenario.is_latest)
                    .map(|sb| sb.breakdown.multiplied_total_pts)
                    .unwrap_or(0.0);
                rp.scenario_diff_vs_latest = (rp.expected_tt_score - lat_score).round();

                let mut comps: Vec<ScenarioComparisonItem> = evals_by_scen
                    .iter()
                    .map(|sb| {
                        let exp_pts = sb.breakdown.multiplied_total_pts.round();
                        ScenarioComparisonItem {
                            scenario_id: sb.scenario.scenario_id,
                            scenario_name: sb.scenario.name.clone(),
                            short_name: sb.scenario.short_name.clone(),
                            is_latest: sb.scenario.is_latest,
                            is_recommended: sb.scenario.scenario_id == rp.scenario_id,
                            expected_tt_score: exp_pts,
                            diff_vs_latest: (exp_pts - lat_score).round(),
                            deck_pattern: sb.deck.deck_pattern.clone(),
                            borrow_name: sb
                                .deck
                                .borrow_card
                                .as_ref()
                                .map(|b| short_card_name(&b.name))
                                .unwrap_or_else(|| "—".to_string()),
                            projected_speed: sb.stats["Speed"],
                            projected_stamina: sb.stats["Stamina"],
                            projected_power: sb.stats["Power"],
                            projected_guts: sb.stats["Guts"],
                            projected_wit: sb.stats["Wit"],
                            skill_budget_count: sb.budget_count,
                            key_note: sb.deck.scenario_bonus_summary.clone(),
                        }
                    })
                    .collect();
                comps.sort_by(|a, b| b.expected_tt_score.total_cmp(&a.expected_tt_score));
                rp.scenario_comparisons = comps;
            }
        }

        populate_category_scenario_summary(master, &mut cp, &cat_runners, &all_scenarios, forced_scenario_id);
        if cp.is_previous_scenario_better {
            any_prev_better = true;
        }

        cp.runners = cat_runners;
        plan.categories.push(cp);
        per_cat_runner_strengths.push(strengths);
        per_cat_dist_apts.push(dist_apts);
        per_cat_dist_s_probs.push(dist_s_probs);
        per_cat_eval_lists.push(evals_cat);
        per_cat_style_clash.push(clashes_cat);
    }

    on_progress(OptProgress {
        fraction: 0.92,
        stage: i18n::t("opt.prog.veterans"),
        detail: String::new(),
    });

    // Finalize Plan with 12-runner Plackett-Luce race model & exact Weekly Extreme-Value Statistics
    let mut plan_grid: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
    for cat in 0..plan.categories.len().min(5) {
        let cp = &plan.categories[cat];
        for (i, rp) in cp.runners.iter().take(3).enumerate() {
            let surf_apt = master
                .cards
                .get(&rp.card_id)
                .map(|m| m.get_surface_aptitude(cat).max(7))
                .unwrap_or(7);
            let st_apt = master
                .cards
                .get(&rp.card_id)
                .map(|m| m.get_style_aptitude(rp.style_id).max(7))
                .unwrap_or(7);
            let (ref evals, has_conc) = per_cat_eval_lists[cat][i];
            plan_grid[cat][i] = Some(SlotRunnerSummary {
                style_id: rp.style_id,
                race_strength: per_cat_runner_strengths[cat][i],
                rank_score: rp.projected_rank_score,
                surf_apt,
                dist_apt: per_cat_dist_apts[cat][i],
                dist_s_prob: per_cat_dist_s_probs[cat][i],
                st_apt,
                speed: rp.projected_stats.get("Speed").copied().unwrap_or(1200),
                wit: rp.projected_stats.get("Wit").copied().unwrap_or(900),
                skill_pts: rp.score_breakdown.skill_activation_pts,
                skill_var: compute_skill_activation_variance(evals),
                has_concentration: has_conc,
                extra_penalty_base: 0.0,
            });
        }
    }

    let peak_eval = evaluate_team_15_weekly_peak(&plan_grid, support_bonus_pct, config.prefer_style_diversity, true);

    plan.planned_team_rating = peak_eval.team_rating;
    plan.planned_team_rank = master.resolve_team_rank(peak_eval.team_rating);
    plan.opponent_bonus_pct = peak_eval.opp_bonus_pct;
    plan.win_streak_bonus_pct = peak_eval.streak_bonus_pct;
    plan.team_score_multiplier = peak_eval.team_multiplier;

    let mut total_avg_plan = 0.0;
    let mut total_hi_plan = 0.0;
    let mut total_base_plan = 0.0;

    for cat in 0..plan.categories.len() {
        let cp = &mut plan.categories[cat];
        let outcome = &peak_eval.outcomes[cat];
        cp.win_prob_pct = (outcome.p_win * 100.0).round() as i32;

        let mut cat_avg_sum = 0.0;
        let mut cat_hi_sum = 0.0;

        for (i, rp) in cp.runners.iter_mut().enumerate() {
            let st_apt = master
                .cards
                .get(&rp.card_id)
                .map(|m| m.get_style_aptitude(rp.style_id).max(7))
                .unwrap_or(7);
            let (_, has_conc) = &per_cat_eval_lists[cat][i];
            let has_clash = per_cat_style_clash[cat][i];

            apply_race_outcome_to_breakdown(
                &mut rp.score_breakdown,
                outcome.runner_placement_pts[i] + outcome.runner_win_margin_pts[i],
                outcome.runner_std_time_pts[i],
                rp.projected_stats.get("Wit").copied().unwrap_or(900),
                rp.projected_stats.get("Speed").copied().unwrap_or(1200),
                st_apt,
                *has_conc,
                has_clash,
                rp.is_ace,
                peak_eval.team_multiplier,
            );
            let avg_runner = peak_eval.runner_avg[cat][i].round();
            let hi_runner = peak_eval.runner_peak[cat][i].round();
            let sig_r = peak_eval.runner_sigma[cat][i];
            let hi_eff_mult = compute_additive_multiplier(peak_eval.team_multiplier, rp.is_ace);

            let old_mult = compute_additive_multiplier(est_team_mult, rp.is_ace);
            let scale = if old_mult > 0.0 { hi_eff_mult / old_mult } else { 1.0 };
            rp.scenario_diff_vs_latest = (rp.scenario_diff_vs_latest * scale).round();
            for sc_cmp in &mut rp.scenario_comparisons {
                sc_cmp.expected_tt_score = (sc_cmp.expected_tt_score * scale).round();
                sc_cmp.diff_vs_latest = (sc_cmp.diff_vs_latest * scale).round();
            }

            rp.score_breakdown.support_bonus_pct_real = support_bonus_pct;
            rp.score_breakdown.multiplied_total_pts = hi_runner;
            rp.score_breakdown.score_range_low = (avg_runner - 1.0 * sig_r).max(0.0).round();
            rp.score_breakdown.score_range_high = (hi_runner + 0.75 * sig_r).round();
            rp.expected_tt_score = hi_runner;

            total_base_plan += rp.score_breakdown.base_total_pts + rp.score_breakdown.ace_bonus_pts;
            cat_avg_sum += avg_runner;
            cat_hi_sum += hi_runner;
        }

        let ratio = if est_team_mult > 0.0 {
            peak_eval.team_multiplier / est_team_mult
        } else {
            1.0
        };
        for sc_cmp in &mut cp.scenario_comparisons {
            sc_cmp.expected_tt_score = (sc_cmp.expected_tt_score * ratio).round();
            sc_cmp.diff_vs_latest = (sc_cmp.diff_vs_latest * ratio).round();
        }
        cp.latest_scenario_score = (cp.latest_scenario_score * ratio).round();
        cp.scenario_score_diff = (cp.scenario_score_diff * ratio).round();

        cp.avg_category_score = (cat_avg_sum + peak_eval.cat_bonus_avg[cat]).round();
        cp.category_team_bonus_pts = peak_eval.cat_bonus_peak[cat].round();
        cp.total_category_score = (cat_hi_sum + cp.category_team_bonus_pts).round();

        total_base_plan += outcome.sweep_bonus_base + 2000.0;
        total_avg_plan += cp.avg_category_score;
        total_hi_plan += cp.total_category_score;
    }

    plan.any_previous_scenario_better = any_prev_better;
    plan.expected_avg_tt_score = total_avg_plan.round();
    plan.total_expected_tt_score = total_hi_plan.round();
    plan.total_base_score = total_base_plan.round();

    // Current Veterans evaluation using the exact same 12-runner model & dual metrics
    let (current_team, cur_base_total, cur_avg_score, cur_rating, cur_opp_hi, cur_mult_hi) =
        build_current_veterans_team(master, account, support_bonus_pct);
    plan.current_team_tt_score = current_team.total_score;
    plan.current_avg_tt_score = cur_avg_score;
    plan.current_team = current_team;
    plan.current_base_score = cur_base_total.round();
    plan.current_team_rating = cur_rating;
    plan.current_team_rank = master.resolve_team_rank(cur_rating);
    plan.current_opponent_bonus_pct = cur_opp_hi;
    plan.current_team_multiplier = cur_mult_hi;

    on_progress(OptProgress {
        fraction: 0.96,
        stage: i18n::t("opt.prog.friends"),
        detail: String::new(),
    });

    plan.upgrade_priorities = build_upgrade_priorities(&plan);
    plan.support_lb_spikes = compute_support_lb_spikes(master, account);
    analyze_friends(account, &mut plan);

    on_progress(OptProgress {
        fraction: 1.0,
        stage: String::new(),
        detail: String::new(),
    });

    Some(plan)
}

#[allow(clippy::too_many_arguments)]
fn simulate_with_parents(
    master: &MasterData,
    mc: Option<&MasterCard>,
    rarity: i32,
    deck: &SupportDeckPlan,
    p1: Option<&LocalParentOption>,
    p2: Option<&UmaMoeCandidate>,
    cat_index: usize,
    style_id: i32,
    scen: Option<&MasterScenario>,
    affinity_score: i32,
    rollouts: usize,
) -> (HashMap<String, i32>, i32) {
    let sim_cards: Vec<SimCard> = deck
        .cards
        .iter()
        .map(|c| SimCard::from_deck_entry(c, None))
        .collect();
    let rec_sum: f64 = deck.recommended_blue_array.iter().sum();
    let blues = if p2.is_some_and(|u| !u.blue_tags.is_empty()) || rec_sum <= 1.0 {
        parse_blue_sparks(p1, p2, cat_index)
    } else {
        let p1_only = parse_blue_sparks(p1, Some(&UmaMoeCandidate { blue_tags: vec!["x 0★".into()], ..Default::default() }), cat_index);
        let mut blended = [0.0_f64; 5];
        for s in 0..5 {
            blended[s] = p1_only[s] + 0.5 * deck.recommended_blue_array[s];
        }
        blended
    };
    let pool = &master.track_pools[cat_index.min(4)];
    let target_spd = scen.map(|s| s.cap_speed).unwrap_or(1500);
    let rec_hp_hint = if cat_index >= 2 { 0.055 } else { 0.0 };
    let target_sta = Some(estimate_pool_required_stamina(
        pool,
        cat_index,
        style_id,
        target_spd,
        620,
        rec_hp_hint,
    ));
    let res = simulate_career_mc(&sim_cards, mc, rarity, blues, cat_index, scen, 0.0, target_sta, affinity_score, rollouts);
    let mut map = HashMap::new();
    map.insert("Speed".into(), res.stats[0]);
    map.insert("Stamina".into(), res.stats[1]);
    map.insert("Power".into(), res.stats[2]);
    map.insert("Guts".into(), res.stats[3]);
    map.insert("Wit".into(), res.stats[4]);
    (map, res.sp_budget)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_card_for_slot(
    master: &MasterData,
    affinity: &mut AffinityCalculator,
    deck_opt: &SupportDeckOptimizer,
    oc: &OwnedCard,
    cat: usize,
    style_id: i32,
    account: &AccountData,
    deck_cache: &mut HashMap<i64, SupportDeckPlan>,
    deck_pool_cache: &mut HashMap<i64, BaseDeckPool>,
    p1_cache: &mut HashMap<i64, Option<LocalParentOption>>,
    team_multiplier: f64,
    marginal_rank_weight: f64,
    search_scenarios: &[i32],
) -> CandidateEval {
    let mc = oc.master.as_ref().unwrap();
    let mut ev = CandidateEval {
        card: oc.clone(),
        category_index: cat,
        style_id,
        score: 0.0,
        race_strength: 3800.0,
        projected_rank_score: 20_000,
        surf_apt: mc.get_surface_aptitude(cat).max(7),
        dist_apt: mc.get_distance_aptitude(cat).max(7),
        dist_s_prob: 0.35,
        st_apt: mc.get_style_aptitude(style_id).max(7),
        proj_spd: 1400,
        proj_wit: 1000,
        skill_pts: 0.0,
        skill_var: 0.0,
        has_concentration: false,
        inheritance_tax: 0.0,
        unique_name: master.get_skill_name(mc.unique_skill_id),
        awakening_notes: Vec::new(),
    };

    let p1_key = ((oc.chara_id as i64) << 8) | (cat as u32 as i64);
    let p1_opt = if let Some(cached) = p1_cache.get(&p1_key) {
        cached.clone()
    } else {
        let pp = build_parent_plan(master, affinity, mc, account, cat, style_id, 0, None, None);
        p1_cache.insert(p1_key, pp.parent_1.clone());
        pp.parent_1
    };

    let surf_apt = mc.get_surface_aptitude(cat);
    let dist_apt = mc.get_distance_aptitude(cat);
    let st_apt = mc.get_style_aptitude(style_id);
    let eff_surf = surf_apt.max(7);
    let eff_dist = 7;
    let eff_st = st_apt.max(7);

    let mut inheritance_tax = 0.0;
    if surf_apt < 7 { inheritance_tax -= ((7 - surf_apt) as f64) * 450.0; }
    if dist_apt < 7 { inheritance_tax -= ((7 - dist_apt) as f64) * 350.0; }
    if st_apt < 7 { inheritance_tax -= ((7 - st_apt) as f64) * 180.0; }
    if surf_apt >= 7 && dist_apt >= 7 { inheritance_tax += 220.0; }

    let mut best_score = f64::NEG_INFINITY;
    let mut best_wit = 900;
    let mut tmp_parents = ParentPairPlan::default();
    tmp_parents.parent_1 = p1_opt.clone();
    let (est_dist_s_prob, est_aff) = estimate_parent_pair_dist_s_prob(mc, &tmp_parents, cat);

    for &sid in search_scenarios {
        let Some(sc_obj) = master.scenarios.get(&sid) else { continue };
        let dk_key = ((oc.chara_id as i64) << 24) | ((cat as u32 as i64) << 16) | ((style_id as u32 as i64) << 8) | (sid as u32 as i64);
        if !deck_cache.contains_key(&dk_key) {
            // thorough = true ensures every trainee is tested under Speed, Guts, Power, and Mixed decks!
            let dk = deck_opt.build_best_deck_with_mode(
                Some(mc),
                oc.rarity,
                account,
                cat,
                style_id,
                Some(sc_obj),
                Some(deck_pool_cache),
                false,
                true,
            );
            deck_cache.insert(dk_key, dk);
        }
        let deck = deck_cache.get(&dk_key).unwrap();
        let (proj_stats, sp_budget) = simulate_with_parents(
            master,
            Some(mc),
            oc.rarity,
            deck,
            p1_opt.as_ref(),
            None,
            cat,
            style_id,
            Some(sc_obj),
            est_aff,
            16,
        );
        let proj_wit = proj_stats["Wit"];

        let rec_skills = build_recommended_skills(master, &ev, deck, &tmp_parents, cat, style_id, proj_wit);
        let eval_list = evaluate_sp_budgeted_skills(master, &rec_skills, sp_budget, deck, cat, style_id, &proj_stats, oc.rarity);
        let has_conc = has_concentration_skill(&eval_list);
        let pool = &master.track_pools[cat.min(4)];

        let bd = compute_runner_score(
            pool,
            cat,
            style_id,
            eff_surf,
            eff_dist,
            est_dist_s_prob,
            eff_st,
            proj_stats["Speed"],
            proj_stats["Stamina"],
            proj_stats["Power"],
            proj_stats["Guts"],
            proj_wit,
            &eval_list,
            has_conc,
            false,
            false,
            team_multiplier,
            0.0,
            0.0,
        );

        let mut rec_hp_pct = 0.0;
        let mut race_perf = 0.0;
        for se in &eval_list {
            if se.is_compatible {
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
        }
        let race_strength = compute_runner_race_strength(
            pool,
            cat,
            style_id,
            eff_surf,
            eff_dist,
            est_dist_s_prob,
            eff_st,
            proj_stats["Speed"],
            proj_stats["Stamina"],
            proj_stats["Power"],
            proj_stats["Guts"],
            proj_wit,
            rec_hp_pct,
            race_perf,
        );
        let rank_score = estimate_runner_rank_score(
            master,
            &proj_stats,
            &eval_list,
            oc.rarity,
            if oc.rarity >= 3 { 6 } else { 5 },
        );
        let rank_contrib = (rank_score as f64) * marginal_rank_weight;
        let cand_score = bd.base_total_pts + rank_contrib + inheritance_tax;
        if cand_score > best_score {
            best_score = cand_score;
            best_wit = proj_wit;
            ev.race_strength = race_strength;
            ev.projected_rank_score = rank_score;
            ev.surf_apt = eff_surf;
            ev.dist_apt = eff_dist;
            ev.dist_s_prob = est_dist_s_prob;
            ev.st_apt = eff_st;
            ev.proj_spd = proj_stats["Speed"];
            ev.proj_wit = proj_wit;
            ev.skill_pts = bd.skill_activation_pts;
            ev.skill_var = compute_skill_activation_variance(&eval_list);
            ev.has_concentration = has_conc;
            ev.inheritance_tax = inheritance_tax;
        }
    }

    ev.score = best_score;
    for aw in &mc.awakening_skills {
        if aw.need_rank > oc.talent_level {
            let a_ev = evaluate_skill(master, aw.skill_id, cat, style_id, best_wit, oc.rarity, 1);
            if a_ev.is_compatible && a_ev.expected_tt_score >= 700.0 {
                ev.awakening_notes.push(i18n::tf(
                    "opt.awakening_unlock",
                    &[&aw.need_rank.to_string(), &master.get_skill_name(aw.skill_id)],
                ));
            }
        }
    }
    ev
}

#[derive(Clone, Copy)]
struct OptSlotItem {
    entity_id: i64,
    chara_id: i32,
    style_id: i32,
    scalar_score: f64,
    summary: SlotRunnerSummary,
    src_cat: usize,
    src_style: usize,
    src_idx: usize,
}

fn eval_opt_grid(grid: &[[Option<OptSlotItem>; 3]; 5], support_bonus_pct: f64, prefer_diversity: bool) -> f64 {
    let mut sum_grid = [[None; 3]; 5];
    for c in 0..5 {
        for s in 0..3 {
            sum_grid[c][s] = grid[c][s].map(|it| it.summary);
        }
    }
    evaluate_team_15_weekly_peak(&sum_grid, support_bonus_pct, prefer_diversity, false).objective_score
}

fn collect_top_opt_cands(
    list: &[OptSlotItem],
    forced_style: Option<i32>,
    max_n: usize,
    out: &mut [OptSlotItem; 4],
) -> usize {
    let mut cnt = 0_usize;
    for &cand in list {
        if forced_style.is_some_and(|fst| cand.style_id != fst) {
            continue;
        }
        out[cnt] = cand;
        cnt += 1;
        if cnt >= max_n || cnt >= 4 {
            break;
        }
    }
    cnt
}

fn optimize_nonlinear_15_slots(
    grid: &mut [[Option<OptSlotItem>; 3]; 5],
    cands_by_cat_chara: &[HashMap<i32, Vec<OptSlotItem>>; 5],
    all_charas: &[i32],
    locked_slot: &[[bool; 3]; 5],
    forced_style: &[[Option<i32>; 3]; 5],
    support_bonus_pct: f64,
    prefer_diversity: bool,
) {
    let mut used_charas: HashSet<i32> = HashSet::with_capacity(16);
    for row in grid.iter() {
        for it in row.iter().flatten() {
            used_charas.insert(it.chara_id);
        }
    }

    let eps = 5.0_f64;
    let mut buf1 = [OptSlotItem {
        entity_id: 0,
        chara_id: 0,
        style_id: 1,
        scalar_score: 0.0,
        summary: SlotRunnerSummary::default(),
        src_cat: 0,
        src_style: 1,
        src_idx: 0,
    }; 4];
    let mut buf2 = buf1;
    let mut buf3 = buf1;

    let mut improved = true;
    let mut guard = 0;
    while improved && guard < 45 {
        improved = false;
        guard += 1;
        let cur_total = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);

        // Neighborhood 1: Style / outfit / veteran-variant flip within the same slot
        let mut best_flip: Option<(usize, usize, OptSlotItem, f64)> = None;
        let mut best_flip_obj = cur_total + eps;
        for c in 0..5 {
            for sl in 0..3 {
                if locked_slot[c][sl] {
                    continue;
                }
                let Some(orig) = grid[c][sl] else { continue };
                let Some(list) = cands_by_cat_chara[c].get(&orig.chara_id) else { continue };
                for &cand in list {
                    if cand.entity_id == orig.entity_id && cand.style_id == orig.style_id {
                        continue;
                    }
                    if forced_style[c][sl].is_some_and(|fst| cand.style_id != fst) {
                        continue;
                    }
                    grid[c][sl] = Some(cand);
                    let o = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);
                    if o > best_flip_obj {
                        best_flip_obj = o;
                        best_flip = Some((c, sl, cand, o));
                    }
                }
                grid[c][sl] = Some(orig);
            }
        }
        if let Some((c, sl, cand, _)) = best_flip {
            grid[c][sl] = Some(cand);
            improved = true;
            continue;
        }

        // Neighborhood 2: Cross-category 2-slot swaps
        'swap2: for c1 in 0..5 {
            for s1 in 0..3 {
                if locked_slot[c1][s1] {
                    continue;
                }
                let Some(orig1) = grid[c1][s1] else { continue };
                for c2 in (c1 + 1)..5 {
                    for s2 in 0..3 {
                        if locked_slot[c2][s2] {
                            continue;
                        }
                        let Some(orig2) = grid[c2][s2] else { continue };
                        let (Some(l1), Some(l2)) = (
                            cands_by_cat_chara[c1].get(&orig2.chara_id),
                            cands_by_cat_chara[c2].get(&orig1.chara_id),
                        ) else {
                            continue;
                        };
                        let n1 = collect_top_opt_cands(l1, forced_style[c1][s1], 2, &mut buf1);
                        let n2 = collect_top_opt_cands(l2, forced_style[c2][s2], 2, &mut buf2);
                        for i1 in 0..n1 {
                            for i2 in 0..n2 {
                                grid[c1][s1] = Some(buf1[i1]);
                                grid[c2][s2] = Some(buf2[i2]);
                                let nt = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);
                                if nt > cur_total + eps {
                                    improved = true;
                                    break 'swap2;
                                }
                            }
                        }
                        grid[c1][s1] = Some(orig1);
                        grid[c2][s2] = Some(orig2);
                    }
                }
            }
        }
        if improved {
            continue;
        }

        // Neighborhood 3: Bench replacement from unused characters
        'bench: for &chara_id in all_charas {
            if used_charas.contains(&chara_id) {
                continue;
            }
            for c in 0..5 {
                let Some(list) = cands_by_cat_chara[c].get(&chara_id) else { continue };
                for sl in 0..3 {
                    if locked_slot[c][sl] {
                        continue;
                    }
                    let Some(orig) = grid[c][sl] else { continue };
                    let n1 = collect_top_opt_cands(list, forced_style[c][sl], 2, &mut buf1);
                    for i1 in 0..n1 {
                        grid[c][sl] = Some(buf1[i1]);
                        let nt = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);
                        if nt > cur_total + eps {
                            used_charas.remove(&orig.chara_id);
                            used_charas.insert(chara_id);
                            improved = true;
                            break 'bench;
                        }
                    }
                    grid[c][sl] = Some(orig);
                }
            }
        }
        if improved {
            continue;
        }

        // Neighborhood 4: 3-way cyclic swaps across distinct categories
        'swap3: for c1 in 0..5 {
            for c2 in (c1 + 1)..5 {
                for c3 in (c2 + 1)..5 {
                    for s1 in 0..3 {
                        if locked_slot[c1][s1] { continue; }
                        let Some(o1) = grid[c1][s1] else { continue };
                        for s2 in 0..3 {
                            if locked_slot[c2][s2] { continue; }
                            let Some(o2) = grid[c2][s2] else { continue };
                            for s3 in 0..3 {
                                if locked_slot[c3][s3] { continue; }
                                let Some(o3) = grid[c3][s3] else { continue };

                                // Cycle A: o1 -> c2, o2 -> c3, o3 -> c1
                                if let (Some(l1), Some(l2), Some(l3)) = (
                                    cands_by_cat_chara[c1].get(&o3.chara_id),
                                    cands_by_cat_chara[c2].get(&o1.chara_id),
                                    cands_by_cat_chara[c3].get(&o2.chara_id),
                                ) {
                                    let n1 = collect_top_opt_cands(l1, forced_style[c1][s1], 1, &mut buf1);
                                    let n2 = collect_top_opt_cands(l2, forced_style[c2][s2], 1, &mut buf2);
                                    let n3 = collect_top_opt_cands(l3, forced_style[c3][s3], 1, &mut buf3);
                                    if n1 > 0 && n2 > 0 && n3 > 0 {
                                        grid[c1][s1] = Some(buf1[0]);
                                        grid[c2][s2] = Some(buf2[0]);
                                        grid[c3][s3] = Some(buf3[0]);
                                        let nt = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);
                                        if nt > cur_total + eps {
                                            improved = true;
                                            break 'swap3;
                                        }
                                        grid[c1][s1] = Some(o1);
                                        grid[c2][s2] = Some(o2);
                                        grid[c3][s3] = Some(o3);
                                    }
                                }

                                // Cycle B: o1 -> c3, o3 -> c2, o2 -> c1
                                if let (Some(l1), Some(l2), Some(l3)) = (
                                    cands_by_cat_chara[c1].get(&o2.chara_id),
                                    cands_by_cat_chara[c2].get(&o3.chara_id),
                                    cands_by_cat_chara[c3].get(&o1.chara_id),
                                ) {
                                    let n1 = collect_top_opt_cands(l1, forced_style[c1][s1], 1, &mut buf1);
                                    let n2 = collect_top_opt_cands(l2, forced_style[c2][s2], 1, &mut buf2);
                                    let n3 = collect_top_opt_cands(l3, forced_style[c3][s3], 1, &mut buf3);
                                    if n1 > 0 && n2 > 0 && n3 > 0 {
                                        grid[c1][s1] = Some(buf1[0]);
                                        grid[c2][s2] = Some(buf2[0]);
                                        grid[c3][s3] = Some(buf3[0]);
                                        let nt = eval_opt_grid(grid, support_bonus_pct, prefer_diversity);
                                        if nt > cur_total + eps {
                                            improved = true;
                                            break 'swap3;
                                        }
                                        grid[c1][s1] = Some(o1);
                                        grid[c2][s2] = Some(o2);
                                        grid[c3][s3] = Some(o3);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn solve_global_assignment(
    pool: &[[Vec<CandidateEval>; 5]; 5],
    pinned: &HashMap<String, i32>,
    style_overrides: &HashMap<String, i32>,
    prefer_diversity: bool,
    support_bonus_pct: f64,
) -> [[Option<CandidateEval>; 3]; 5] {
    let mut grid: [[Option<OptSlotItem>; 3]; 5] = Default::default();
    let mut used_charas = HashSet::new();
    let mut all_chara_set = HashSet::new();
    let mut cands_by_cat_chara: [HashMap<i32, Vec<OptSlotItem>>; 5] = Default::default();

    for c in 0..5 {
        for s in 1..=4 {
            for (idx, ce) in pool[c][s].iter().enumerate() {
                all_chara_set.insert(ce.card.chara_id);
                cands_by_cat_chara[c]
                    .entry(ce.card.chara_id)
                    .or_default()
                    .push(OptSlotItem {
                        entity_id: ce.card.card_id as i64,
                        chara_id: ce.card.chara_id,
                        style_id: ce.style_id,
                        scalar_score: ce.score,
                        summary: ce.to_slot_summary(),
                        src_cat: c,
                        src_style: s,
                        src_idx: idx,
                    });
            }
        }
        for list in cands_by_cat_chara[c].values_mut() {
            list.sort_by(|a, b| b.scalar_score.total_cmp(&a.scalar_score));
            list.truncate(4);
        }
    }
    let mut all_charas: Vec<i32> = all_chara_set.into_iter().collect();
    all_charas.sort_unstable();

    let mut locked_slot = [[false; 3]; 5];
    let mut forced_style: [[Option<i32>; 3]; 5] = [[None; 3]; 5];
    for cat in 0..5 {
        let cat_id = CATEGORY_IDS[cat];
        for sl in 0..3 {
            let key = format!("{}_{}", cat_id, sl);
            let fst = style_overrides.get(&key).copied().filter(|s| (1..=4).contains(s));
            forced_style[cat][sl] = fst;
            if let Some(&pin_card_id) = pinned.get(&key) {
                let mut best_pin: Option<OptSlotItem> = None;
                for s in 1..=4 {
                    if let Some(st_id) = fst {
                        if s != st_id {
                            continue;
                        }
                    }
                    for (idx, ce) in pool[cat][s as usize].iter().enumerate() {
                        if ce.card.card_id == pin_card_id && best_pin.is_none_or(|b| ce.score > b.scalar_score) {
                            best_pin = Some(OptSlotItem {
                                entity_id: ce.card.card_id as i64,
                                chara_id: ce.card.chara_id,
                                style_id: ce.style_id,
                                scalar_score: ce.score,
                                summary: ce.to_slot_summary(),
                                src_cat: cat,
                                src_style: s as usize,
                                src_idx: idx,
                            });
                        }
                    }
                }
                if best_pin.is_none() {
                    for s in 1..=4 {
                        for (idx, ce) in pool[cat][s].iter().enumerate() {
                            if ce.card.card_id == pin_card_id && best_pin.is_none_or(|b| ce.score > b.scalar_score) {
                                best_pin = Some(OptSlotItem {
                                    entity_id: ce.card.card_id as i64,
                                    chara_id: ce.card.chara_id,
                                    style_id: ce.style_id,
                                    scalar_score: ce.score,
                                    summary: ce.to_slot_summary(),
                                    src_cat: cat,
                                    src_style: s,
                                    src_idx: idx,
                                });
                            }
                        }
                    }
                }
                if let Some(bp) = best_pin {
                    if !used_charas.contains(&bp.chara_id) {
                        used_charas.insert(bp.chara_id);
                        grid[cat][sl] = Some(bp);
                        locked_slot[cat][sl] = true;
                    }
                }
            }
        }
    }

    let cat_order = [4, 3, 2, 0, 1];
    for _pass in 0..3 {
        for &cat in &cat_order {
            let Some(empty_slot) = (0..3).find(|&k| grid[cat][k].is_none()) else { continue };
            let mut used_styles = HashSet::new();
            for k in 0..3 {
                if let Some(r) = &grid[cat][k] {
                    used_styles.insert(r.style_id);
                }
            }
            let mut best: Option<OptSlotItem> = None;
            let mut best_val = f64::NEG_INFINITY;
            for s in 1..=4 {
                if forced_style[cat][empty_slot].is_some_and(|fst| s != fst) {
                    continue;
                }
                let pen = if prefer_diversity && used_styles.contains(&s) { 1500.0 } else { 0.0 };
                for (idx, ce) in pool[cat][s as usize].iter().enumerate() {
                    if used_charas.contains(&ce.card.chara_id) {
                        continue;
                    }
                    let val = ce.score - pen;
                    if val > best_val {
                        best_val = val;
                        best = Some(OptSlotItem {
                            entity_id: ce.card.card_id as i64,
                            chara_id: ce.card.chara_id,
                            style_id: ce.style_id,
                            scalar_score: ce.score,
                            summary: ce.to_slot_summary(),
                            src_cat: cat,
                            src_style: s as usize,
                            src_idx: idx,
                        });
                    }
                }
            }
            if let Some(b) = best {
                used_charas.insert(b.chara_id);
                grid[cat][empty_slot] = Some(b);
            }
        }
    }

    optimize_nonlinear_15_slots(
        &mut grid,
        &cands_by_cat_chara,
        &all_charas,
        &locked_slot,
        &forced_style,
        support_bonus_pct,
        prefer_diversity,
    );

    let mut result: [[Option<CandidateEval>; 3]; 5] = Default::default();
    for c in 0..5 {
        for sl in 0..3 {
            if let Some(it) = grid[c][sl] {
                result[c][sl] = Some(pool[it.src_cat][it.src_style][it.src_idx].clone());
            }
        }
    }
    result
}

fn build_current_veterans_team(
    master: &MasterData,
    account: &AccountData,
    support_bonus_pct: f64,
) -> (CurrentTeamPlan, f64, f64, i32, f64, f64) {
    let mut ct = CurrentTeamPlan::default();
    if account.veterans.is_empty() {
        let mult = compute_total_team_multiplier(support_bonus_pct, 15.0, 0.0);
        return (ct, 0.0, 0.0, 0, 15.0, mult);
    }
    let search_mult = compute_total_team_multiplier(support_bonus_pct, 165.0, DEFAULT_WIN_STREAK_PCT);

    let mut vpool: [[Vec<VetEval<'_>>; 5]; 5] = Default::default();
    for v in &account.veterans {
        for cat in 0..5 {
            let surf = if cat == 4 { v.proper_dirt } else { v.proper_turf };
            let dist = match cat {
                0 => v.proper_short,
                2 => v.proper_medium,
                3 => v.proper_long,
                _ => v.proper_mile,
            };
            if surf < 5 || dist < 5 {
                continue;
            }
            for &st in &STYLE_IDS {
                let st_apt = match st {
                    1 => v.proper_front,
                    2 => v.proper_pace,
                    3 => v.proper_late,
                    _ => v.proper_end,
                };
                if st_apt < 5 {
                    continue;
                }
                vpool[cat][st as usize].push(score_veteran(master, v, cat, st, surf, dist, st_apt, false, false, search_mult));
            }
        }
    }

    let mut cands_by_cat_chara: [HashMap<i32, Vec<OptSlotItem>>; 5] = Default::default();
    let mut all_chara_set = HashSet::new();
    for c in 0..5 {
        for s in 1..=4 {
            for (idx, ve) in vpool[c][s].iter().enumerate() {
                all_chara_set.insert(ve.vet.chara_id);
                cands_by_cat_chara[c]
                    .entry(ve.vet.chara_id)
                    .or_default()
                    .push(OptSlotItem {
                        entity_id: ve.vet.trained_chara_id,
                        chara_id: ve.vet.chara_id,
                        style_id: ve.style_id,
                        scalar_score: ve.score,
                        summary: ve.to_slot_summary(),
                        src_cat: c,
                        src_style: s,
                        src_idx: idx,
                    });
            }
        }
        // Keep top variants per style + highest rank variant per character so search explores style & Team Rank tradeoffs quickly
        for list in cands_by_cat_chara[c].values_mut() {
            list.sort_by(|a, b| b.scalar_score.total_cmp(&a.scalar_score));
            let mut kept: Vec<OptSlotItem> = Vec::with_capacity(5);
            let mut seen_style = [false; 5];
            for &it in list.iter() {
                let st = (it.style_id as usize).min(4);
                if !seen_style[st] {
                    seen_style[st] = true;
                    kept.push(it);
                }
            }
            if let Some(&best_rank_it) = list.iter().max_by_key(|it| it.summary.rank_score) {
                if !kept
                    .iter()
                    .any(|k| k.entity_id == best_rank_it.entity_id && k.style_id == best_rank_it.style_id)
                {
                    kept.push(best_rank_it);
                }
            }
            kept.sort_by(|a, b| b.scalar_score.total_cmp(&a.scalar_score));
            *list = kept;
        }
    }
    let mut all_charas: Vec<i32> = all_chara_set.into_iter().collect();
    all_charas.sort_unstable();

    let mut vet_grid: [[Option<OptSlotItem>; 3]; 5] = Default::default();
    let mut used_charas = HashSet::new();
    let order = [4, 3, 2, 0, 1];
    for _pass in 0..3 {
        for &cat in &order {
            let Some(sl) = (0..3).find(|&k| vet_grid[cat][k].is_none()) else { continue };
            let mut used_styles = HashSet::new();
            for k in 0..3 {
                if let Some(ve) = &vet_grid[cat][k] {
                    used_styles.insert(ve.style_id);
                }
            }
            let mut best: Option<OptSlotItem> = None;
            let mut best_val = f64::NEG_INFINITY;
            for s in 1..=4 {
                let pen = if used_styles.contains(&s) { 1500.0 } else { 0.0 };
                for (idx, ve) in vpool[cat][s as usize].iter().enumerate() {
                    if used_charas.contains(&ve.vet.chara_id) {
                        continue;
                    }
                    if ve.score - pen > best_val {
                        best_val = ve.score - pen;
                        best = Some(OptSlotItem {
                            entity_id: ve.vet.trained_chara_id,
                            chara_id: ve.vet.chara_id,
                            style_id: ve.style_id,
                            scalar_score: ve.score,
                            summary: ve.to_slot_summary(),
                            src_cat: cat,
                            src_style: s as usize,
                            src_idx: idx,
                        });
                    }
                }
            }
            if let Some(b) = best {
                used_charas.insert(b.chara_id);
                vet_grid[cat][sl] = Some(b);
            }
        }
    }

    let no_lock = [[false; 3]; 5];
    let no_force: [[Option<i32>; 3]; 5] = [[None; 3]; 5];
    optimize_nonlinear_15_slots(
        &mut vet_grid,
        &cands_by_cat_chara,
        &all_charas,
        &no_lock,
        &no_force,
        support_bonus_pct,
        true,
    );

    let mut chosen: [[Option<VetEval<'_>>; 3]; 5] = Default::default();
    for c in 0..5 {
        for sl in 0..3 {
            if let Some(it) = vet_grid[c][sl] {
                chosen[c][sl] = Some(vpool[it.src_cat][it.src_style][it.src_idx].clone());
            }
        }
    }

    struct VetCatTmp {
        entries: Vec<CurrentRunnerEntry>,
        st_apts: Vec<i32>,
        concs: Vec<bool>,
        clashes: Vec<bool>,
    }

    let mut vet_grid_final: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
    let mut raw_cats: Vec<VetCatTmp> = Vec::with_capacity(5);

    for cat in 0..5 {
        let mut style_counts: HashMap<i32, i32> = HashMap::new();
        for sl in 0..3 {
            if let Some(ve) = &chosen[cat][sl] {
                *style_counts.entry(ve.style_id).or_insert(0) += 1;
            }
        }
        let mut items: Vec<(CurrentRunnerEntry, SlotRunnerSummary, i32, bool, bool)> = Vec::new();
        for sl in 0..3 {
            let Some(ve) = &chosen[cat][sl] else { continue };
            let v = ve.vet;
            let surf = if cat == 4 { v.proper_dirt } else { v.proper_turf };
            let dist = match cat {
                0 => v.proper_short,
                2 => v.proper_medium,
                3 => v.proper_long,
                _ => v.proper_mile,
            };
            let st_apt = match ve.style_id {
                1 => v.proper_front,
                2 => v.proper_pace,
                3 => v.proper_late,
                _ => v.proper_end,
            };
            let has_clash = style_counts.get(&ve.style_id).copied().unwrap_or(0) > 1;
            let final_ve = score_veteran(master, v, cat, ve.style_id, surf, dist, st_apt, has_clash, false, search_mult);
            let (skill_details, dead_skill_count) = build_veteran_skill_details(master, v, cat, ve.style_id);
            let summary = final_ve.to_slot_summary();
            let entry = CurrentRunnerEntry {
                category_index: cat,
                category_name: i18n::category_name(cat),
                trained_chara_id: v.trained_chara_id,
                card_id: v.card_id,
                chara_id: v.chara_id,
                name: v.name.clone(),
                rank_score: v.rank_score,
                speed: v.speed,
                stamina: v.stamina,
                power: v.power,
                guts: v.guts,
                wiz: v.wiz,
                style_id: ve.style_id,
                style_name: style_name_en(ve.style_id).to_string(),
                surface_apt: aptitude_letter(surf).to_string(),
                distance_apt: aptitude_letter(dist).to_string(),
                style_apt: aptitude_letter(st_apt).to_string(),
                skill_count: v.skill_ids.len() as i32,
                dead_skill_count,
                skill_details,
                estimated_tt_score: final_ve.breakdown.multiplied_total_pts,
                score_breakdown: final_ve.breakdown,
                warnings: final_ve.warnings,
                ..Default::default()
            };
            items.push((entry, summary, st_apt, final_ve.has_concentration, has_clash));
        }
        items.sort_by(|a, b| b.0.estimated_tt_score.total_cmp(&a.0.estimated_tt_score));

        let mut tmp = VetCatTmp {
            entries: Vec::with_capacity(3),
            st_apts: Vec::with_capacity(3),
            concs: Vec::with_capacity(3),
            clashes: Vec::with_capacity(3),
        };
        for (idx, (mut e, sum, s_apt, has_c, has_cl)) in items.into_iter().enumerate() {
            e.slot_index = idx;
            e.slot_key = format!("{}_{}", CATEGORY_IDS[cat], idx);
            e.is_ace = idx == 0;
            if idx < 3 {
                vet_grid_final[cat][idx] = Some(sum);
            }
            tmp.entries.push(e);
            tmp.st_apts.push(s_apt);
            tmp.concs.push(has_c);
            tmp.clashes.push(has_cl);
        }
        raw_cats.push(tmp);
    }

    let vet_peak = evaluate_team_15_weekly_peak(&vet_grid_final, support_bonus_pct, true, true);
    let cur_opp_hi = vet_peak.opp_bonus_pct;
    let mult_hi = vet_peak.team_multiplier;

    let mut grand_hi = 0.0;
    let mut grand_avg = 0.0;
    let mut total_base_score = 0.0;

    for cat in 0..5 {
        let mut list = std::mem::take(&mut raw_cats[cat].entries);
        let outcome = &vet_peak.outcomes[cat];
        let mut cat_avg_sum = 0.0;
        let mut cat_hi_sum = 0.0;

        for (i, e) in list.iter_mut().enumerate() {
            apply_race_outcome_to_breakdown(
                &mut e.score_breakdown,
                outcome.runner_placement_pts[i] + outcome.runner_win_margin_pts[i],
                outcome.runner_std_time_pts[i],
                e.wiz,
                e.speed,
                raw_cats[cat].st_apts[i],
                raw_cats[cat].concs[i],
                raw_cats[cat].clashes[i],
                e.is_ace,
                mult_hi,
            );
            let avg_runner = vet_peak.runner_avg[cat][i].round();
            let hi_runner = vet_peak.runner_peak[cat][i].round();
            let sig_r = vet_peak.runner_sigma[cat][i];

            e.score_breakdown.support_bonus_pct_real = support_bonus_pct;
            e.score_breakdown.multiplied_total_pts = hi_runner;
            e.score_breakdown.score_range_low = (avg_runner - 1.0 * sig_r).max(0.0).round();
            e.score_breakdown.score_range_high = (hi_runner + 0.75 * sig_r).round();
            e.estimated_tt_score = hi_runner;

            total_base_score += e.score_breakdown.base_total_pts + e.score_breakdown.ace_bonus_pts;
            cat_avg_sum += avg_runner;
            cat_hi_sum += hi_runner;
        }

        let cat_avg = (cat_avg_sum + vet_peak.cat_bonus_avg[cat]).round();
        let cat_bonus_hi = vet_peak.cat_bonus_peak[cat].round();
        let cat_hi = (cat_hi_sum + cat_bonus_hi).round();

        total_base_score += outcome.sweep_bonus_base + 2000.0;
        grand_avg += cat_avg;
        grand_hi += cat_hi;

        ct.categories.push(CategoryPlanLite {
            category_index: cat,
            category_id: CATEGORY_IDS[cat].to_string(),
            category_name_ru: i18n::category_name(cat),
            runners: list,
            category_team_bonus_pts: cat_bonus_hi,
            total_category_score: cat_hi,
            avg_category_score: cat_avg,
            win_prob_pct: (outcome.p_win * 100.0).round() as i32,
        });
    }
    ct.total_score = grand_hi.round();
    (ct, total_base_score, grand_avg.round(), vet_peak.team_rating, cur_opp_hi, mult_hi)
}

#[allow(clippy::too_many_arguments)]
fn score_veteran<'a>(
    master: &MasterData,
    v: &'a TrainedChara,
    cat: usize,
    style_id: i32,
    surf: i32,
    dist: i32,
    st_apt: i32,
    has_clash: bool,
    is_ace: bool,
    team_multiplier: f64,
) -> VetEval<'a> {
    let mut warns = Vec::new();
    let mut evals = Vec::new();
    let mut has_conc = false;
    let mut rec_hp_pct = 0.0;
    let mut race_perf = 0.0;

    for &sk_id in &v.skill_ids {
        let lv = v.skill_levels.get(&sk_id).copied().unwrap_or(1);
        let se = evaluate_skill(master, sk_id, cat, style_id, v.wiz, v.rarity, lv);
        if se.is_concentration {
            has_conc = true;
        }
        if se.is_compatible {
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
        evals.push(se);
    }

    let vet_dist_s_prob = if dist >= 8 { 1.0 } else { 0.0 };
    let pool = &master.track_pools[cat.min(4)];
    let bd = compute_runner_score(
        pool, cat, style_id, surf, dist, vet_dist_s_prob, st_apt, v.speed, v.stamina, v.power, v.guts, v.wiz, &evals, has_conc, has_clash, is_ace,
        team_multiplier, 0.0, 0.0,
    );
    let race_strength = compute_runner_race_strength(
        pool, cat, style_id, surf, dist, vet_dist_s_prob, st_apt, v.speed, v.stamina, v.power, v.guts, v.wiz, rec_hp_pct, race_perf,
    );

    if cat == 3 && v.stamina < 800 { warns.push(i18n::t("opt.vet_warn_long_sta")); }
    if cat == 2 && v.stamina < 650 { warns.push(i18n::t("opt.vet_warn_med_sta")); }
    if surf < 7 { warns.push(i18n::tf("opt.vet_warn_surf", &[aptitude_letter(surf)])); }
    if dist < 7 { warns.push(i18n::tf("opt.vet_warn_dist", &[aptitude_letter(dist)])); }
    if has_clash { warns.push(i18n::t("opt.vet_warn_style_dup")); }
    if v.wiz < 600 {
        warns.push(i18n::tf(
            "opt.vet_warn_low_wit",
            &[&v.wiz.to_string(), &bd.projected_wit_proc_pct.to_string()],
        ));
    }

    VetEval {
        vet: v,
        style_id,
        score: bd.base_total_pts,
        breakdown: bd,
        has_concentration: has_conc,
        race_strength,
        surf_apt: surf,
        dist_apt: dist,
        st_apt,
        skill_var: compute_skill_activation_variance(&evals),
        warnings: warns.join("; "),
    }
}

fn build_upgrade_priorities(plan: &TeamTrialsPlan) -> Vec<UpgradePriorityItem> {
    let mut list = Vec::new();
    for c in 0..plan.categories.len().min(plan.current_team.categories.len()) {
        let pc = &plan.categories[c];
        let cc = &plan.current_team.categories[c];
        for (s, rp) in pc.runners.iter().enumerate() {
            let cur = cc.runners.get(s);
            let cur_score = cur.map(|x| x.estimated_tt_score).unwrap_or(0.0);
            let gain = (rp.expected_tt_score - cur_score).round();
            list.push(UpgradePriorityItem {
                priority_rank: 0,
                slot_key: rp.slot_key.clone(),
                category_name: pc.category_name_ru.clone(),
                current_name: cur
                    .map(|x| format!("{} ({})", x.name, x.rank_score))
                    .unwrap_or_else(|| i18n::t("opt.empty_slot")),
                current_score: cur_score as i32,
                planned_name: rp.name.clone(),
                planned_score: rp.expected_tt_score,
                gain,
                action_summary: i18n::tf(
                    "opt.upgrade_action",
                    &[&rp.name, &rp.style_name, &rp.scenario_short_name, &rp.deck.deck_pattern],
                ),
            });
        }
    }
    list.sort_by(|a, b| b.gain.total_cmp(&a.gain));
    for (i, item) in list.iter_mut().enumerate() {
        item.priority_rank = (i + 1) as i32;
    }
    list
}

fn build_recommended_skills(
    master: &MasterData,
    ce: &CandidateEval,
    deck: &SupportDeckPlan,
    parents: &ParentPairPlan,
    cat: usize,
    style_id: i32,
    wit: i32,
) -> Vec<RecommendedSkillItem> {
    build_recommended_skills_for_card(
        master,
        ce.card.master.as_ref(),
        ce.card.rarity,
        ce.card.talent_level,
        deck,
        parents,
        cat,
        style_id,
        wit,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_recommended_skills_for_card(
    master: &MasterData,
    mc_opt: Option<&MasterCard>,
    rarity: i32,
    talent_level: i32,
    deck: &SupportDeckPlan,
    parents: &ParentPairPlan,
    cat: usize,
    style_id: i32,
    wit: i32,
) -> Vec<RecommendedSkillItem> {
    let mut result = Vec::new();
    let mut seen_ids = HashSet::new();
    let u_lv = rarity.max(3);

    if let Some(mc) = mc_opt {
        if mc.unique_skill_id > 0 {
            let src = i18n::t("opt.skill_src_own_unique");
            add_skill_item(master, &mut result, &mut seen_ids, mc.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, u_lv, true, true, 2);
        }
    }
    if let Some(p1) = &parents.parent_1 {
        if let Some(p1_card) = master.cards.get(&p1.card_id) {
            if p1_card.unique_skill_id > 0 {
                let src = i18n::t("opt.skill_src_p1_unique");
                add_skill_item(master, &mut result, &mut seen_ids, p1_card.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, 1, false, false, 3);
            }
        }
    }
    if let Some(p2) = &parents.selected_rental_parent_2 {
        if let Some(p2_card) = master.cards.get(&p2.main_card_id) {
            if p2_card.unique_skill_id > 0 {
                let src = i18n::t("opt.skill_src_p2_unique");
                add_skill_item(master, &mut result, &mut seen_ids, p2_card.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, 1, false, false, 3);
            }
        }
    }

    let mut evolved_ranks = HashSet::new();
    if let Some(mc) = mc_opt {
        for ev in &mc.evolved_skills {
            let locked = ev.need_rank > talent_level;
            let before = result.len();
            let src = i18n::tf("opt.skill_src_evo", &[&ev.need_rank.to_string()]);
            add_skill_item(master, &mut result, &mut seen_ids, ev.skill_id, "pink", &src, locked, cat, style_id, wit, rarity, 1, false, false, 2);
            if result.len() > before && !locked {
                evolved_ranks.insert(ev.need_rank);
            }
        }
    }

    let mut gold_pool = Vec::new();
    let mut white_pool = Vec::new();

    if let Some(mc) = mc_opt {
        for aw in &mc.awakening_skills {
            let is_gold = master.skills.get(&aw.skill_id).is_some_and(|s| s.rarity == 2);
            if is_gold && evolved_ranks.contains(&aw.need_rank) {
                continue;
            }
            let locked = aw.need_rank > talent_level;
            let dest = if is_gold { &mut gold_pool } else { &mut white_pool };
            let src = i18n::tf("opt.skill_src_awake", &[&aw.need_rank.to_string()]);
            add_skill_item(master, dest, &mut seen_ids, aw.skill_id, if is_gold { "gold" } else { "white" }, &src, locked, cat, style_id, wit, rarity, 1, false, false, 2);
        }
    }

    for dc in &deck.cards {
        let Some(msc) = master.support_cards.get(&dc.support_card_id) else { continue };
        for &sk_id in &msc.event_skill_ids {
            let is_gold = master.skills.get(&sk_id).is_some_and(|s| s.rarity == 2);
            let dest = if is_gold { &mut gold_pool } else { &mut white_pool };
            let src = i18n::tf("opt.skill_src_event", &[&short_card_name(&dc.name)]);
            add_skill_item(
                master,
                dest,
                &mut seen_ids,
                sk_id,
                if is_gold { "gold" } else { "white" },
                &src,
                false,
                cat,
                style_id,
                wit,
                rarity,
                1,
                false,
                false,
                1,
            );
        }
        for &sk_id in &msc.hint_skill_ids {
            let is_gold = master.skills.get(&sk_id).is_some_and(|s| s.rarity == 2);
            let dest = if is_gold { &mut gold_pool } else { &mut white_pool };
            let src = i18n::tf("opt.skill_src_hint", &[&short_card_name(&dc.name)]);
            add_skill_item(master, dest, &mut seen_ids, sk_id, if is_gold { "gold" } else { "white" }, &src, false, cat, style_id, wit, rarity, 1, false, false, 0);
        }
    }

    gold_pool.sort_by(|a, b| {
        b.tt_per_100_sp
            .cmp(&a.tt_per_100_sp)
            .then_with(|| b.expected_tt_score.cmp(&a.expected_tt_score))
    });
    white_pool.sort_by(|a, b| {
        a.is_sp_trap
            .cmp(&b.is_sp_trap)
            .then_with(|| b.tt_per_100_sp.cmp(&a.tt_per_100_sp))
            .then_with(|| b.expected_tt_score.cmp(&a.expected_tt_score))
    });
    result.extend(gold_pool);
    for w in white_pool {
        if result.len() >= 36 {
            break;
        }
        result.push(w);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn add_skill_item(
    master: &MasterData,
    dest: &mut Vec<RecommendedSkillItem>,
    seen_ids: &mut HashSet<i32>,
    skill_id: i32,
    color_tier: &str,
    source: &str,
    is_locked: bool,
    cat: usize,
    style_id: i32,
    wit: i32,
    chara_rarity: i32,
    skill_lv: i32,
    force_include: bool,
    is_own_unique: bool,
    source_kind: u8,
) {
    if skill_id <= 0 || seen_ids.contains(&skill_id) {
        return;
    }
    let ev = evaluate_skill(master, skill_id, cat, style_id, wit, chara_rarity, skill_lv);
    if !force_include && !ev.is_compatible {
        return;
    }
    let ms = master.skills.get(&skill_id);
    let mut item = RecommendedSkillItem {
        skill_id,
        name: ms.map(|s| s.name.clone()).unwrap_or_else(|| master.get_skill_name(skill_id)),
        description: ms.map(|s| s.description.clone()).unwrap_or_default(),
        rarity: ms.map(|s| s.rarity).unwrap_or(1),
        color_tier: color_tier.to_string(),
        source: source.to_string(),
        is_locked,
        is_own_unique,
        source_kind,
        reliability_pct: (ev.reliability * 100.0).round() as i32,
        expected_tt_score: ev.expected_tt_score.round() as i32,
        ..Default::default()
    };
    populate_skill_item(&mut item, ms, Some(&ev));
    seen_ids.insert(skill_id);
    dest.push(item);
}

fn build_locked_awakening_items(
    master: &MasterData,
    oc: &OwnedCard,
    cat: usize,
    style_id: i32,
    wit: i32,
) -> Vec<RecommendedSkillItem> {
    let mut list = Vec::new();
    let Some(mc) = &oc.master else { return list };
    for aw in &mc.awakening_skills {
        if aw.need_rank <= oc.talent_level {
            continue;
        }
        let a_ev = evaluate_skill(master, aw.skill_id, cat, style_id, wit, oc.rarity, 1);
        if !a_ev.is_compatible || a_ev.expected_tt_score < 700.0 {
            continue;
        }
        let ms = master.skills.get(&aw.skill_id);
        let is_gold = ms.is_some_and(|s| s.rarity == 2);
        let mut item = RecommendedSkillItem {
            skill_id: aw.skill_id,
            name: ms.map(|s| s.name.clone()).unwrap_or_else(|| master.get_skill_name(aw.skill_id)),
            description: ms.map(|s| s.description.clone()).unwrap_or_default(),
            rarity: ms.map(|s| s.rarity).unwrap_or(1),
            color_tier: if is_gold { "gold" } else { "white" }.to_string(),
            source: i18n::tf("opt.skill_src_pot", &[&aw.need_rank.to_string()]),
            is_locked: true,
            reliability_pct: (a_ev.reliability * 100.0).round() as i32,
            expected_tt_score: a_ev.expected_tt_score.round() as i32,
            ..Default::default()
        };
        populate_skill_item(&mut item, ms, Some(&a_ev));
        list.push(item);
    }
    list
}

#[allow(clippy::too_many_arguments)]
fn evaluate_sp_budgeted_skills(
    master: &MasterData,
    rec_skills: &[RecommendedSkillItem],
    sp_budget: i32,
    deck: &SupportDeckPlan,
    cat: usize,
    style_id: i32,
    proj_stats: &HashMap<String, i32>,
    chara_rarity: i32,
) -> Vec<SkillEvaluation> {
    let spd = proj_stats.get("Speed").copied().unwrap_or(1200);
    let sta = proj_stats.get("Stamina").copied().unwrap_or(700);
    let gut = proj_stats.get("Guts").copied().unwrap_or(600);
    let wit = proj_stats.get("Wit").copied().unwrap_or(900);

    let pool = &master.track_pools[cat.min(4)];
    let (_, unrecovered_deficit) = compute_course_pool_stamina_survival(pool, cat, style_id, 7, 0.35, spd, sta, gut, wit, 0.0);

    let deck_meta: Vec<(i32, f64, f64)> = deck
        .cards
        .iter()
        .map(|c| {
            let hf = if c.hint_freq > 0 {
                c.hint_freq as f64
            } else {
                master
                    .support_cards
                    .get(&c.support_card_id)
                    .map(|m| compute_support_effects(m, c.level).hint_freq)
                    .unwrap_or(0.0)
            };
            (c.support_card_id, c.hint_levels as f64, hf)
        })
        .collect();

    // Realistic career hint availability: deterministically unlock support hint skills (`source_kind == 0`)
    // proportional to each card's Poisson drop probability (prevents cherry-picking 100% of hints).
    let mut hint_pool: Vec<&RecommendedSkillItem> = rec_skills
        .iter()
        .filter(|sk| !sk.is_locked && sk.source_kind == 0)
        .collect();
    hint_pool.sort_by_key(|sk| sk.skill_id);
    let mut allowed_hint_ids: HashSet<i32> = HashSet::with_capacity(hint_pool.len());
    let mut hint_acc = 0.35_f64;
    for sk in hint_pool {
        let p_hit = deck_hint_availability_prob(master, sk.skill_id, &deck_meta);
        hint_acc += p_hit;
        if hint_acc >= 1.0 {
            hint_acc -= 1.0;
            allowed_hint_ids.insert(sk.skill_id);
        }
    }

    let mut seen_skill_ids: HashSet<i32> = HashSet::new();
    let mut mckp_cands: Vec<MckpCandidate> = Vec::with_capacity(rec_skills.len() + 8);

    for sk in rec_skills {
        if sk.is_locked {
            continue;
        }
        if sk.source_kind == 0 && !allowed_hint_ids.contains(&sk.skill_id) {
            continue;
        }
        let lv = if sk.is_own_unique { chara_rarity.max(3) } else { 1 };
        let ev = evaluate_skill(master, sk.skill_id, cat, style_id, wit, chara_rarity, lv);
        if !ev.is_compatible || (!sk.is_own_unique && ev.is_sp_trap) {
            continue;
        }
        if !seen_skill_ids.insert(sk.skill_id) {
            continue;
        }

        let eff_sp_cost = expected_skill_sp_cost(
            master,
            &ev,
            sk.source_kind == 1,
            sk.source_kind == 2,
            sk.source_kind == 3,
            &deck_meta,
        );
        let rec_bonus = if ev.is_recovery && unrecovered_deficit > 0.01 {
            let cov = ((ev.recovery_hp_pct * ev.effective_proc_prob) / unrecovered_deficit).min(1.0);
            cov * unrecovered_deficit * 3200.0
        } else {
            0.0
        };
        let value = ev.base_trigger_pts * ev.effective_proc_prob
            + ev.race_perf_bonus * ev.effective_proc_prob * 0.28
            + rec_bonus;
        mckp_cands.push(MckpCandidate {
            ev: ev.clone(),
            group_id: ev.group_id,
            eff_sp_cost,
            value,
        });

        // Also offer the White prerequisite as a cheaper alternative inside the same MCKP group
        if !ev.is_native_unique && ev.is_gold_or_evolved {
            let lookup_id = master.evolved_base_gold_id.get(&sk.skill_id).copied().unwrap_or(sk.skill_id);
            let prereq_id = master.skills.get(&lookup_id).map(|s| s.prereq_skill_id).unwrap_or(0);
            if prereq_id > 0 && seen_skill_ids.insert(prereq_id) {
                let p_ev = evaluate_skill(master, prereq_id, cat, style_id, wit, chara_rarity, 1);
                if p_ev.is_compatible && !p_ev.is_sp_trap {
                    let p_cost = expected_skill_sp_cost(master, &p_ev, false, sk.source_kind == 2, false, &deck_meta);
                    let p_rec = if p_ev.is_recovery && unrecovered_deficit > 0.01 {
                        let cov = ((p_ev.recovery_hp_pct * p_ev.effective_proc_prob) / unrecovered_deficit).min(1.0);
                        cov * unrecovered_deficit * 3200.0
                    } else {
                        0.0
                    };
                    let p_val = p_ev.base_trigger_pts * p_ev.effective_proc_prob
                        + p_ev.race_perf_bonus * p_ev.effective_proc_prob * 0.28
                        + p_rec;
                    mckp_cands.push(MckpCandidate {
                        ev: p_ev.clone(),
                        group_id: p_ev.group_id,
                        eff_sp_cost: p_cost,
                        value: p_val,
                    });
                }
            }
        }
    }

    // ~20% SP reserved for unhinted filler or event misses; per-skill hint dilution handles card-specific discounts
    let usable_sp = ((sp_budget as f64) * 0.80).round() as i32;
    solve_mckp_skills(master, &mckp_cands, usable_sp, 10)
}

fn has_concentration_skill(evals: &[SkillEvaluation]) -> bool {
    evals.iter().any(|e| e.is_concentration)
}

fn collect_target_skills(
    master: &MasterData,
    ce: &CandidateEval,
    deck: &SupportDeckPlan,
    cat: usize,
    style_id: i32,
) -> Vec<String> {
    let mut res = Vec::new();
    if !ce.unique_name.is_empty() {
        res.push(format!("{} (Unique)", ce.unique_name));
    }
    if let Some(mc) = &ce.card.master {
        for aw in &mc.awakening_skills {
            if aw.need_rank > ce.card.talent_level {
                continue;
            }
            let se = evaluate_skill_default(master, aw.skill_id, cat, style_id);
            if se.is_compatible {
                let sn = master.get_skill_name(aw.skill_id);
                if !res.contains(&sn) {
                    res.push(sn);
                }
            }
        }
    }
    for dc in &deck.cards {
        for ks in &dc.key_skills {
            if !res.contains(ks) {
                res.push(ks.clone());
            }
            if res.len() >= 12 {
                return res;
            }
        }
    }
    res
}

fn build_all_aptitudes(mc: &MasterCard) -> HashMap<String, String> {
    let mut d = HashMap::new();
    d.insert("Turf".into(), aptitude_letter(mc.proper_turf).into());
    d.insert("Dirt".into(), aptitude_letter(mc.proper_dirt).into());
    d.insert("Short".into(), aptitude_letter(mc.proper_short).into());
    d.insert("Mile".into(), aptitude_letter(mc.proper_mile).into());
    d.insert("Medium".into(), aptitude_letter(mc.proper_medium).into());
    d.insert("Long".into(), aptitude_letter(mc.proper_long).into());
    d.insert("Front".into(), aptitude_letter(mc.proper_front).into());
    d.insert("Pace".into(), aptitude_letter(mc.proper_pace).into());
    d.insert("Late".into(), aptitude_letter(mc.proper_late).into());
    d.insert("End".into(), aptitude_letter(mc.proper_end).into());
    d
}

fn short_card_name(full_name: &str) -> String {
    if let Some(idx) = full_name.find(']') {
        return full_name[idx + 1..].trim().to_string();
    }
    full_name.to_string()
}

fn build_target_stats(cat_index: usize, scen: &MasterScenario) -> HashMap<String, i32> {
    let mut d = HashMap::new();
    d.insert("Speed".into(), scen.cap_speed);
    d.insert("Stamina".into(), if cat_index == 3 { 1150 } else if cat_index == 2 { 900 } else { 580 });
    d.insert("Power".into(), if cat_index <= 1 || cat_index == 4 { 1200 } else { 1050 });
    d.insert("Guts".into(), 650);
    d.insert("Wit".into(), 1150);
    d
}

fn build_scenario_caps_dict(scen: &MasterScenario) -> HashMap<String, i32> {
    let mut d = HashMap::new();
    d.insert("Speed".into(), scen.cap_speed);
    d.insert("Stamina".into(), scen.cap_stamina);
    d.insert("Power".into(), scen.cap_power);
    d.insert("Guts".into(), scen.cap_guts);
    d.insert("Wit".into(), scen.cap_wit);
    d
}

fn format_growth(mc: &MasterCard) -> String {
    let mut p = Vec::new();
    if mc.talent_speed > 0 { p.push(format!("Spd +{}%", mc.talent_speed)); }
    if mc.talent_stamina > 0 { p.push(format!("Sta +{}%", mc.talent_stamina)); }
    if mc.talent_pow > 0 { p.push(format!("Pow +{}%", mc.talent_pow)); }
    if mc.talent_guts > 0 { p.push(format!("Gut +{}%", mc.talent_guts)); }
    if mc.talent_wiz > 0 { p.push(format!("Wit +{}%", mc.talent_wiz)); }
    p.join(" · ")
}

fn build_runner_notes(oc: &OwnedCard, cat: usize, aw_notes: &[String]) -> String {
    let mut notes = Vec::new();
    if let Some(mc) = &oc.master {
        if mc.get_surface_aptitude(cat) < 7 {
            notes.push(i18n::t("opt.build_note_surf"));
        }
        if mc.get_distance_aptitude(cat) < 7 {
            notes.push(i18n::t("opt.build_note_dist"));
        } else {
            notes.push(i18n::t("opt.build_note_s_rank"));
        }
    }
    if cat >= 2 {
        notes.push(i18n::t("opt.build_note_gold_rec"));
    }
    if let Some(first) = aw_notes.first() {
        notes.push(first.clone());
    }
    notes.join(". ")
}

fn build_scenario_reason(cat_index: usize, scen: &MasterScenario, deck: &SupportDeckPlan, diff_vs_latest: f64) -> String {
    if scen.is_latest {
        return if cat_index >= 2 {
            i18n::t("opt.gm_reason_long_med")
        } else {
            i18n::t("opt.gm_reason_default")
        };
    }
    if scen.scenario_id == 3 {
        let mut reasons = Vec::new();
        if diff_vs_latest > 0.0 {
            let d = (diff_vs_latest.round() as i32).to_string();
            reasons.push(i18n::tf("opt.prev_better_diff", &[&d, "Grand Masters"]));
        }
        reasons.push(i18n::t("opt.gc_reason_cap_sp"));
        for c in &deck.cards {
            if c.support_card_id == 30052 && !c.is_borrow {
                reasons.push(i18n::tf("opt.gc_reason_own_hello", &[&c.limit_break.to_string()]));
                break;
            }
        }
        if !deck.scenario_bonus_summary.is_empty() {
            reasons.push(deck.scenario_bonus_summary.clone());
        }
        return reasons.join(" · ");
    }
    if scen.scenario_id == 4 {
        return i18n::tf(
            "opt.tb_reason",
            &[
                &deck.total_race_bonus.to_string(),
                &(diff_vs_latest.round() as i32).to_string(),
                "GM",
            ],
        );
    }
    i18n::tf(
        "opt.prev_better_generic",
        &[&scen.short_name, &(diff_vs_latest.round() as i32).to_string()],
    )
}

fn populate_category_scenario_summary(
    master: &MasterData,
    cp: &mut CategoryPlan,
    runners: &[RunnerPlan],
    all_scenarios: &[i32],
    forced_scenario_id: i32,
) {
    let mut comps = Vec::new();
    let mut latest_sum = 0.0;
    let mut best_sid = 5;
    let mut best_sum = f64::NEG_INFINITY;

    for &sid in all_scenarios {
        let Some(sc_obj) = master.get_scenario(sid) else { continue };
        let mut sum = 0.0;
        let (mut spd_s, mut sta_s, mut pow_s, mut wit_s) = (0.0, 0.0, 0.0, 0.0);
        for r in runners {
            if let Some(rc) = r.scenario_comparisons.iter().find(|x| x.scenario_id == sid) {
                sum += rc.expected_tt_score;
                spd_s += rc.projected_speed as f64;
                sta_s += rc.projected_stamina as f64;
                pow_s += rc.projected_power as f64;
                wit_s += rc.projected_wit as f64;
            }
        }
        let n = runners.len().max(1) as f64;
        let exp = sum.round();
        if sc_obj.is_latest {
            latest_sum = exp;
        }
        if exp > best_sum {
            best_sum = exp;
            best_sid = sid;
        }
        comps.push(ScenarioComparisonItem {
            scenario_id: sid,
            scenario_name: sc_obj.name.clone(),
            short_name: sc_obj.short_name.clone(),
            is_latest: sc_obj.is_latest,
            expected_tt_score: exp,
            projected_speed: (spd_s / n).round() as i32,
            projected_stamina: (sta_s / n).round() as i32,
            projected_power: (pow_s / n).round() as i32,
            projected_wit: (wit_s / n).round() as i32,
            ..Default::default()
        });
    }

    let sel_sid = if forced_scenario_id > 0 { forced_scenario_id } else { best_sid };
    for c in &mut comps {
        c.diff_vs_latest = (c.expected_tt_score - latest_sum).round();
        c.is_recommended = c.scenario_id == sel_sid;
    }
    comps.sort_by(|a, b| b.expected_tt_score.total_cmp(&a.expected_tt_score));

    if let Some(selected) = comps.iter().find(|c| c.is_recommended).cloned() {
        cp.recommended_scenario_id = selected.scenario_id;
        cp.recommended_scenario_name = selected.scenario_name;
        cp.recommended_scenario_short = selected.short_name.clone();
        cp.latest_scenario_score = latest_sum.round();
        cp.scenario_score_diff = (selected.expected_tt_score - latest_sum).round();
        cp.is_previous_scenario_better = !selected.is_latest && cp.scenario_score_diff > 0.0;
        cp.scenario_reason = if cp.is_previous_scenario_better {
            let lead_deck = runners.first().map(|r| &r.deck);
            if let (Some(win_sc), Some(ld)) = (master.get_scenario(selected.scenario_id), lead_deck) {
                build_scenario_reason(cp.category_index, win_sc, ld, cp.scenario_score_diff)
            } else {
                String::new()
            }
        } else {
            i18n::tf("opt.cat_best_reason", &[&selected.short_name, &cp.category_name_ru])
        };
    }
    cp.scenario_comparisons = comps;
}

fn compute_max_owned_pink(acc: &AccountData) -> HashMap<String, i32> {
    let mut max = HashMap::new();
    for v in &acc.veterans {
        for (k, &val) in &v.lineage_pink_stars {
            let cur = max.get(k).copied().unwrap_or(0);
            if val > cur {
                max.insert(k.clone(), val);
            }
        }
    }
    max
}

pub fn compute_support_lb_spikes(master: &MasterData, account: &AccountData) -> Vec<SupportLbSpike> {
    let mut spikes = Vec::new();
    for osc in &account.owned_supports {
        if osc.limit_break >= 4 {
            continue;
        }
        let Some(msc) = master.support_cards.get(&osc.support_card_id) else {
            continue;
        };
        if msc.rarity < 2 {
            continue;
        }
        let cur_lb = osc.limit_break.clamp(0, 3);
        let next_lb = cur_lb + 1;
        let cur_lv = max_level_for_support(msc.rarity, cur_lb);
        let next_lv = max_level_for_support(msc.rarity, next_lb);

        let cur_st = compute_support_effects(msc, cur_lv);
        let next_st = compute_support_effects(msc, next_lv);
        let sid = master.latest_scenario_id.max(5);
        let cur_score = compute_card_intrinsic_score(&cur_st, sid, false, cur_lb, 0.0);
        let next_score = compute_card_intrinsic_score(&next_st, sid, false, next_lb, 0.0);

        let min_threshold = if msc.rarity == 3 { 95.0 } else { 105.0 };
        if next_score < min_threshold || cur_score <= 1.0 {
            continue;
        }
        let jump_pct = (((next_score - cur_score) / cur_score) * 100.0).round() as i32;

        let unique_unlocked = msc
            .unique_effect
            .as_ref()
            .is_some_and(|u| u.unlock_level > cur_lv && u.unlock_level <= next_lv);
        let spec_jump = next_st.specialty_priority - cur_st.specialty_priority;
        let te_jump = next_st.training_eff - cur_st.training_eff;
        let friend_jump = next_st.friendship_bonus - cur_st.friendship_bonus;
        let sp_unlock = cur_st.skill_point_bonus < 0.5 && next_st.skill_point_bonus >= 1.0;
        let race_jump = next_st.race_bonus - cur_st.race_bonus;

        let qualifies = (unique_unlocked && jump_pct >= 16)
            || (spec_jump >= 35.0 && jump_pct >= 14)
            || (te_jump >= 10.0 && jump_pct >= 14)
            || (friend_jump >= 15.0 && jump_pct >= 14)
            || (sp_unlock && jump_pct >= 15)
            || jump_pct >= 28;
        if !qualifies {
            continue;
        }

        let mut highlights = Vec::new();
        if unique_unlocked {
            highlights.push(i18n::t("lb_spike.hl_unique"));
        }
        if spec_jump >= 35.0 {
            highlights.push(i18n::tf(
                "lb_spike.hl_spec",
                &[
                    &(cur_st.specialty_priority.round() as i32).to_string(),
                    &(next_st.specialty_priority.round() as i32).to_string(),
                ],
            ));
        }
        if te_jump >= 10.0 {
            highlights.push(i18n::tf(
                "lb_spike.hl_te",
                &[
                    &(cur_st.training_eff.round() as i32).to_string(),
                    &(next_st.training_eff.round() as i32).to_string(),
                ],
            ));
        }
        if friend_jump >= 15.0 {
            highlights.push(i18n::tf(
                "lb_spike.hl_friend",
                &[
                    &(cur_st.friendship_bonus.round() as i32).to_string(),
                    &(next_st.friendship_bonus.round() as i32).to_string(),
                ],
            ));
        }
        if sp_unlock {
            highlights.push(i18n::tf(
                "lb_spike.hl_sp",
                &[&(next_st.skill_point_bonus.round() as i32).to_string()],
            ));
        }
        if race_jump >= 10.0 {
            highlights.push(i18n::tf(
                "lb_spike.hl_race",
                &[
                    &(cur_st.race_bonus.round() as i32).to_string(),
                    &(next_st.race_bonus.round() as i32).to_string(),
                ],
            ));
        }

        spikes.push(SupportLbSpike {
            support_card_id: msc.support_card_id,
            name: msc.full_name.clone(),
            type_name: msc.type_name().to_string(),
            rarity_label: rarity_label(msc.rarity).to_string(),
            cur_lb,
            next_lb,
            cur_level: cur_lv,
            next_level: next_lv,
            cur_score: (cur_score * 10.0).round() / 10.0,
            next_score: (next_score * 10.0).round() / 10.0,
            jump_pct,
            highlights,
        });
    }

    spikes.sort_by(|a, b| {
        b.jump_pct
            .cmp(&a.jump_pct)
            .then_with(|| (b.next_score - b.cur_score).total_cmp(&(a.next_score - a.cur_score)))
    });
    spikes.truncate(8);
    spikes
}

fn build_veteran_skill_details(
    master: &MasterData,
    v: &TrainedChara,
    cat: usize,
    style_id: i32,
) -> (Vec<VeteranSkillAuditItem>, i32) {
    let mut list = Vec::with_capacity(v.skill_ids.len());
    let mut dead_cnt = 0;

    for &sk_id in &v.skill_ids {
        let lv = v.skill_levels.get(&sk_id).copied().unwrap_or(1);
        let se = evaluate_skill(master, sk_id, cat, style_id, v.wiz, v.rarity, lv);
        let ms = master.skills.get(&sk_id);
        let rarity = ms.map(|s| s.rarity).unwrap_or(1);
        let color_tier = if se.is_native_unique {
            "rainbow"
        } else if se.is_evolved_pink || rarity >= 6 {
            "pink"
        } else if rarity == 2 {
            "gold"
        } else {
            "white"
        }
        .to_string();

        let is_low_proc = se.is_compatible && !se.is_native_unique && se.effective_proc_prob < 0.35;
        let is_dead = !se.is_compatible || se.is_sp_trap || is_low_proc;
        if is_dead {
            dead_cnt += 1;
        }
        let status_note = if !se.is_compatible {
            i18n::t("vet.skill.incompatible")
        } else if se.is_sp_trap {
            i18n::t("vet.skill.sp_trap")
        } else if is_low_proc {
            i18n::t("vet.skill.low_proc")
        } else {
            String::new()
        };

        let mut tmp_item = RecommendedSkillItem {
            skill_id: sk_id,
            name: ms.map(|s| s.name.clone()).unwrap_or_else(|| master.get_skill_name(sk_id)),
            description: ms.map(|s| s.description.clone()).unwrap_or_default(),
            rarity,
            color_tier: color_tier.clone(),
            reliability_pct: (se.reliability * 100.0).round() as i32,
            expected_tt_score: se.expected_tt_score.round() as i32,
            ..Default::default()
        };
        populate_skill_item(&mut tmp_item, ms, Some(&se));

        list.push(VeteranSkillAuditItem {
            skill_id: sk_id,
            icon_id: tmp_item.icon_id,
            name: tmp_item.name,
            color_tier,
            skill_type_label: tmp_item.skill_type_label,
            is_compatible: se.is_compatible,
            is_sp_trap: se.is_sp_trap,
            is_dead,
            reliability_pct: tmp_item.reliability_pct,
            expected_tt_pts: tmp_item.expected_tt_score,
            status_note,
            effects_text: tmp_item.effects_text,
            conditions_text: tmp_item.conditions_text,
            human_description: tmp_item.human_description,
            description: tmp_item.description,
        });
    }

    list.sort_by(|a, b| {
        b.is_dead
            .cmp(&a.is_dead)
            .then_with(|| b.expected_tt_pts.cmp(&a.expected_tt_pts))
    });
    (list, dead_cnt)
}

pub fn simulate_what_if_build(
    master: &MasterData,
    account: &AccountData,
    run: &RunnerPlan,
    style_override: Option<i32>,
    card_swaps: &HashMap<usize, (i32, bool)>,
    base_team_mult: f64,
) -> WhatIfBuildResult {
    let eff_style = style_override.filter(|s| (1..=4).contains(s)).unwrap_or(run.style_id);
    let cat = run.category_index;
    let scen = master.get_scenario(run.scenario_id);
    let mc = master.cards.get(&run.card_id);

    let mut deck_cards: Vec<DeckCardEntry> = Vec::with_capacity(run.deck.cards.len());
    let mut sim_cards: Vec<SimCard> = Vec::with_capacity(run.deck.cards.len());
    let mut rec_hint_power = 0.0;

    for (idx, orig) in run.deck.cards.iter().enumerate() {
        let (dc, sc) = if let Some(&(rep_id, is_borrow)) = card_swaps.get(&idx) {
            if let Some(msc) = master.support_cards.get(&rep_id) {
                let (lb, lv) = if is_borrow {
                    (4, 50)
                } else if let Some(osc) = account.owned_support_by_id.get(&rep_id) {
                    (osc.limit_break, osc.level)
                } else {
                    (0, max_level_for_support(msc.rarity, 0))
                };
                build_populated_deck_card_entry(master, msc, lb, lv, is_borrow, cat, eff_style, scen, account)
            } else {
                let st_opt = master
                    .support_cards
                    .get(&orig.support_card_id)
                    .map(|m| compute_support_effects(m, orig.level));
                (orig.clone(), SimCard::from_deck_entry(orig, st_opt.as_ref()))
            }
        } else {
            let st_opt = master
                .support_cards
                .get(&orig.support_card_id)
                .map(|m| compute_support_effects(m, orig.level));
            (orig.clone(), SimCard::from_deck_entry(orig, st_opt.as_ref()))
        };

        if let Some(msc) = master.support_cards.get(&dc.support_card_id) {
            for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
                let ev = evaluate_skill_default(master, sk_id, cat, eff_style);
                if ev.is_compatible && ev.is_recovery {
                    rec_hint_power += if ev.is_gold_or_evolved { 70.0 } else { 25.0 };
                }
            }
        }
        deck_cards.push(dc);
        sim_cards.push(sc);
    }

    let mut mod_deck = run.deck.clone();
    mod_deck.cards = deck_cards.clone();
    mod_deck.borrow_card = deck_cards.iter().find(|c| c.is_borrow).cloned();

    let blues = parse_blue_sparks(run.parents.parent_1.as_ref(), run.parents.selected_rental_parent_2.as_ref(), cat);
    let pool = &master.track_pools[cat.min(4)];
    let target_spd = scen.map(|s| s.cap_speed).unwrap_or(1500);
    let target_sta = Some(estimate_pool_required_stamina(
        pool,
        cat,
        eff_style,
        target_spd,
        620,
        if cat >= 2 { 0.055 } else { 0.0 },
    ));
    let (p_dist_s, comb_aff) = if let Some(m) = mc {
        estimate_parent_pair_dist_s_prob(m, &run.parents, cat)
    } else {
        (0.35, 135)
    };
    let sim = simulate_career_mc(&sim_cards, mc, run.rarity, blues, cat, scen, rec_hint_power, target_sta, comb_aff, 48);

    let mut stats = HashMap::new();
    let names = ["Speed", "Stamina", "Power", "Guts", "Wit"];
    let mut delta_stats = HashMap::new();
    for (i, &k) in names.iter().enumerate() {
        stats.insert(k.to_string(), sim.stats[i]);
        let old_v = run.projected_stats.get(k).copied().unwrap_or(sim.stats[i]);
        delta_stats.insert(k.to_string(), sim.stats[i] - old_v);
    }

    let proj_wit = sim.stats[4];
    let rec_skills = build_recommended_skills_for_card(
        master,
        mc,
        run.rarity,
        run.talent_level,
        &mod_deck,
        &run.parents,
        cat,
        eff_style,
        proj_wit,
    );
    let eval_list = evaluate_sp_budgeted_skills(master, &rec_skills, sim.sp_budget, &mod_deck, cat, eff_style, &stats, run.rarity);
    let has_conc = has_concentration_skill(&eval_list);

    let base_surf = mc.map(|m| m.get_surface_aptitude(cat)).unwrap_or(7).max(7);
    let base_dist = mc.map(|m| m.get_distance_aptitude(cat)).unwrap_or(7).max(7);
    let base_st = mc.map(|m| m.get_style_aptitude(eff_style)).unwrap_or(7).max(7);

    let bd = compute_runner_score(
        pool,
        cat,
        eff_style,
        base_surf,
        base_dist,
        p_dist_s,
        base_st,
        sim.stats[0],
        sim.stats[1],
        sim.stats[2],
        sim.stats[3],
        proj_wit,
        &eval_list,
        has_conc,
        run.score_breakdown.has_style_clash,
        run.is_ace,
        base_team_mult,
        0.0,
        0.0,
    );
    let mult = compute_additive_multiplier(base_team_mult, run.is_ace);
    let skill_var = compute_skill_activation_variance(&eval_list);
    let (_, _, non_sk_var) = compute_positioning_and_start_stats(
        proj_wit,
        sim.stats[0],
        base_st,
        has_conc,
        run.score_breakdown.has_style_clash,
    );
    let pl_var_approx = 4_000_000.0 * mult * mult;
    let cov_race = pl_var_approx * 0.80 + (skill_var + non_sk_var) * mult * mult;
    let sigma_ref = 33_000.0_f64;
    let avg_tt = bd.multiplied_total_pts;
    let hi_tt = (avg_tt + WEEKLY_HIGH_SCORE_Z * (cov_race / sigma_ref + avg_tt * 0.022)).round();
    let rank_score = estimate_runner_rank_score(
        master,
        &stats,
        &eval_list,
        run.rarity,
        if run.rarity >= 3 { 6 } else { 5 },
    );

    WhatIfBuildResult {
        style_id: eff_style,
        style_name: style_name_en(eff_style).to_string(),
        stats,
        delta_stats,
        sp_budget: sim.sp_budget,
        rank_score,
        delta_rank: rank_score - run.projected_rank_score,
        tt_score: hi_tt,
        delta_tt: (hi_tt - run.expected_tt_score).round(),
        wit_proc_pct: bd.projected_wit_proc_pct,
        expected_procs: bd.expected_skill_procs,
        deck_cards,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_eff(typ: i32, lv0: i32, lv35: i32, lv40: i32, lv45: i32, lv50: i32) -> SupportEffectRow {
        SupportEffectRow {
            effect_type: typ,
            init: lv0,
            lv5: lv0,
            lv10: lv0,
            lv15: lv0,
            lv20: lv0,
            lv25: lv0,
            lv30: lv0,
            lv35,
            lv40,
            lv45,
            lv50,
        }
    }

    #[test]
    fn lb_spike_detects_major_breakthrough_and_ignores_minor_gain() {
        let mut master = MasterData::default();
        master.latest_scenario_id = 5;

        // Card A (30901): Massive Lv45 breakthrough (Specialty 0 -> 80, Training Eff 5 -> 15, Unique Lv45)
        let card_a = MasterSupportCard {
            support_card_id: 30901,
            chara_id: 1001,
            rarity: 3,
            command_type: 1,
            command_id: 101,
            support_card_type: 1,
            full_name: "[Test Spike] Card A".into(),
            effects: vec![
                mk_eff(1, 20, 20, 20, 35, 35),
                mk_eff(8, 5, 5, 5, 15, 15),
                mk_eff(19, 0, 0, 0, 80, 80),
                mk_eff(14, 25, 25, 25, 25, 25),
            ],
            unique_effect: Some(SupportUniqueEffect {
                unlock_level: 45,
                type_0: 3,
                value_0: 1,
                ..Default::default()
            }),
            ..Default::default()
        };
        // Card B (30902): Flat tiny upgrade LB2 -> LB3 (+5% mood only)
        let card_b = MasterSupportCard {
            support_card_id: 30902,
            chara_id: 1002,
            rarity: 3,
            command_type: 1,
            command_id: 101,
            support_card_type: 1,
            full_name: "[Test Flat] Card B".into(),
            effects: vec![
                mk_eff(1, 30, 30, 30, 30, 30),
                mk_eff(8, 10, 10, 10, 10, 10),
                mk_eff(19, 60, 60, 60, 60, 60),
                mk_eff(2, 20, 20, 25, 30, 35),
            ],
            ..Default::default()
        };
        master.support_cards.insert(30901, card_a);
        master.support_cards.insert(30902, card_b);

        let mut acc = AccountData::default();
        acc.owned_supports = vec![
            OwnedSupportCard { support_card_id: 30901, limit_break: 2, level: 40, ..Default::default() },
            OwnedSupportCard { support_card_id: 30902, limit_break: 2, level: 40, ..Default::default() },
        ];

        let spikes = compute_support_lb_spikes(&master, &acc);
        assert_eq!(spikes.len(), 1, "only major breakthrough Card A should trigger: {:?}", spikes);
        assert_eq!(spikes[0].support_card_id, 30901);
        assert!(spikes[0].jump_pct >= 20);
    }

    #[test]
    fn what_if_sandbox_evaluates_swaps_and_style() {
        let mut master = MasterData::default();
        master.latest_scenario_id = 5;
        master.scenarios.insert(
            5,
            MasterScenario {
                scenario_id: 5,
                cap_speed: 1500,
                cap_stamina: 1400,
                cap_power: 1500,
                cap_guts: 1300,
                cap_wit: 1300,
                ..Default::default()
            },
        );
        let strong_card = MasterSupportCard {
            support_card_id: 30910,
            chara_id: 1010,
            rarity: 3,
            command_type: 1,
            command_id: 101,
            support_card_type: 1,
            full_name: "Strong Speed".into(),
            effects: vec![
                mk_eff(1, 25, 35, 35, 35, 35),
                mk_eff(8, 10, 15, 15, 15, 15),
                mk_eff(19, 50, 80, 80, 80, 80),
            ],
            ..Default::default()
        };
        let weak_card = MasterSupportCard {
            support_card_id: 30911,
            chara_id: 1011,
            rarity: 3,
            command_type: 1,
            command_id: 101,
            support_card_type: 1,
            full_name: "Weak Speed".into(),
            effects: vec![mk_eff(1, 5, 5, 5, 5, 5)],
            ..Default::default()
        };
        master.support_cards.insert(30910, strong_card);
        master.support_cards.insert(30911, weak_card);

        let mut acc = AccountData::default();
        acc.owned_supports.push(OwnedSupportCard { support_card_id: 30910, limit_break: 4, level: 50, ..Default::default() });
        acc.owned_support_by_id.insert(30910, acc.owned_supports[0].clone());

        let mut proj_stats = HashMap::new();
        for k in ["Speed", "Stamina", "Power", "Guts", "Wit"] {
            proj_stats.insert(k.to_string(), 900);
        }
        let mut run = RunnerPlan {
            card_id: 100101,
            rarity: 3,
            talent_level: 5,
            style_id: 1,
            scenario_id: 5,
            category_index: 1,
            expected_tt_score: 70000.0,
            projected_stats: proj_stats,
            ..Default::default()
        };
        run.deck.cards = vec![DeckCardEntry {
            support_card_id: 30911,
            type_name: "Speed".into(),
            level: 30,
            limit_break: 0,
            ..Default::default()
        }];

        let res_base = simulate_what_if_build(&master, &acc, &run, Some(2), &HashMap::new(), 2.0);
        let mut swaps = HashMap::new();
        swaps.insert(0, (30910, false));
        let res = simulate_what_if_build(&master, &acc, &run, Some(2), &swaps, 2.0);
        assert_eq!(res.style_id, 2);
        assert_eq!(res.deck_cards[0].support_card_id, 30910);
        assert!(res.stats["Speed"] > res_base.stats["Speed"] + 80, "strong={} base={}", res.stats["Speed"], res_base.stats["Speed"]);
    }

    #[test]
    fn nonlinear_15_slot_optimizer_resolves_clash_and_respects_pins() {
        let mut pool: [[Vec<CandidateEval>; 5]; 5] = Default::default();
        for chara_idx in 0..16_i32 {
            let cid = 1001 + chara_idx;
            let card_id = cid * 100 + 1;
            let oc = OwnedCard {
                card_id,
                chara_id: cid,
                name: format!("Uma {}", cid),
                chara_name: format!("Uma {}", cid),
                rarity: 3,
                talent_level: 5,
                ..Default::default()
            };
            for cat in 0..5 {
                for &st in &STYLE_IDS {
                    // Make style 1 artificially slightly higher scalar score in Sprint (cat 0) so greedy clashes on style 1,
                    // while style 2 has equal race_strength & rank so nonlinear Good Positioning bonus favors flipping to unique styles!
                    let bonus = if cat == 0 && st == 1 { 50.0 } else { 0.0 };
                    pool[cat][st as usize].push(CandidateEval {
                        card: oc.clone(),
                        category_index: cat,
                        style_id: st,
                        score: 24_000.0 + bonus - (chara_idx as f64) * 5.0,
                        race_strength: 3700.0,
                        projected_rank_score: 21_500,
                        surf_apt: 7,
                        dist_apt: 7,
                        dist_s_prob: 0.35,
                        st_apt: 7,
                        proj_spd: 1450,
                        proj_wit: 1100,
                        skill_pts: 12_000.0,
                        skill_var: 1_500_000.0,
                        has_concentration: true,
                        inheritance_tax: 0.0,
                        unique_name: "U".into(),
                        awakening_notes: Vec::new(),
                    });
                }
            }
        }

        let mut pinned = HashMap::new();
        pinned.insert("sprint_0".to_string(), 1005 * 100 + 1);
        let assigned = solve_global_assignment(&pool, &pinned, &HashMap::new(), true, 21.44);

        assert_eq!(assigned[0][0].as_ref().unwrap().card.card_id, 1005 * 100 + 1);
        // No style clashes in Sprint (all 3 styles distinct)
        let sprint_styles: HashSet<i32> = assigned[0].iter().flatten().map(|c| c.style_id).collect();
        assert_eq!(sprint_styles.len(), 3, "expected 3 distinct styles in Sprint, got {:?}", sprint_styles);
        // 15 unique characters assigned
        let charas: HashSet<i32> = assigned.iter().flatten().flatten().map(|c| c.card.chara_id).collect();
        assert_eq!(charas.len(), 15);
    }
}
