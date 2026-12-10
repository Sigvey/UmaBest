use crate::affinity::AffinityCalculator;
use crate::deck_opt::{BaseDeckPool, SupportDeckOptimizer};
use crate::friend_audit::analyze_friends;
use crate::i18n;
use crate::models::*;
use crate::parent_opt::{
    build_parent_plan, get_pink_distance_factor_name, get_pink_surface_factor_name, required_stars_for_aptitude,
};
use crate::score_engine::{
    compute_account_support_bonus_pct, compute_runner_score, estimate_scenario_bonus_skill_pts,
    estimate_skill_budget_count, project_build_stats,
};
use crate::skill_desc::populate_skill_item;
use crate::skill_eval::{evaluate_skill, evaluate_skill_default, SkillEvaluation};
use chrono::Local;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
struct CandidateEval {
    card: OwnedCard,
    #[allow(dead_code)]
    category_index: usize,
    style_id: i32,
    score: f64,
    unique_name: String,
    awakening_notes: Vec<String>,
}

#[derive(Clone)]
struct ScenarioBuildEval {
    scenario: MasterScenario,
    deck: SupportDeckPlan,
    stats: HashMap<String, i32>,
    rec_skills: Vec<RecommendedSkillItem>,
    budget_count: i32,
    breakdown: TtScoreBreakdown,
}

#[derive(Clone)]
struct VetEval<'a> {
    vet: &'a TrainedChara,
    style_id: i32,
    score: f64,
    breakdown: TtScoreBreakdown,
    warnings: String,
}

pub fn build_optimal_plan(
    master: &MasterData,
    affinity: &mut AffinityCalculator,
    account: &AccountData,
    config: &AppConfig,
    uma_moe_cache_by_slot: &HashMap<String, Vec<UmaMoeCandidate>>,
) -> TeamTrialsPlan {
    let mut plan = TeamTrialsPlan {
        generated_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        ..Default::default()
    };

    if !account.is_loaded || account.owned_cards.is_empty() {
        plan.warnings.push(i18n::t("opt.warn_no_umadump"));
        return plan;
    }
    if !master.is_loaded {
        plan.warnings.push(i18n::t("opt.warn_no_master"));
    }

    let (support_bonus_pct, team_multiplier) = compute_account_support_bonus_pct(account);
    plan.support_bonus_pct = support_bonus_pct;
    plan.team_score_multiplier = team_multiplier;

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
        all_scenarios.iter().take(2).copied().collect()
    };

    let excluded: HashSet<i32> = config.excluded_chara_ids.iter().copied().collect();
    let pinned = &config.pinned_slots;

    let mut pool: [[Vec<CandidateEval>; 5]; 5] = Default::default();
    let max_owned_pink = compute_max_owned_pink(account);
    let deck_opt = SupportDeckOptimizer::new(master);
    let mut deck_cache: HashMap<i64, SupportDeckPlan> = HashMap::new();
    let mut deck_pool_cache: HashMap<i64, BaseDeckPool> = HashMap::new();
    let mut p1_cache: HashMap<i64, Option<LocalParentOption>> = HashMap::new();

    for oc in &account.owned_cards {
        if excluded.contains(&oc.chara_id) {
            continue;
        }
        let Some(mc) = &oc.master else { continue };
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
                let ev = evaluate_card_for_slot(
                    master,
                    affinity,
                    &deck_opt,
                    oc,
                    cat,
                    st,
                    account,
                    &mut deck_cache,
                    &mut deck_pool_cache,
                    &mut p1_cache,
                    team_multiplier,
                    &search_scenarios,
                );
                pool[cat][st as usize].push(ev);
            }
        }
    }

    let assigned = solve_global_assignment(&pool, pinned, config.prefer_style_diversity);

    let mut total_expected = 0.0;
    let mut total_base = 0.0;
    let mut any_prev_better = false;

    for cat in 0..5 {
        let mut cp = CategoryPlan {
            category_index: cat,
            category_id: CATEGORY_IDS[cat].to_string(),
            category_name_ru: i18n::category_name(cat),
            category_name_en: CATEGORY_NAMES_EN[cat].to_string(),
            latest_scenario_short: latest_scen.short_name.clone(),
            ..Default::default()
        };

        let mut style_counts: HashMap<i32, i32> = HashMap::new();
        for slot in 0..3 {
            if let Some(ce) = &assigned[cat][slot] {
                *style_counts.entry(ce.style_id).or_insert(0) += 1;
            }
        }

        let mut cat_runners: Vec<RunnerPlan> = Vec::new();
        let mut per_runner_scen_evals: HashMap<i32, Vec<ScenarioBuildEval>> = HashMap::new();

        for slot in 0..3 {
            let Some(ce) = &assigned[cat][slot] else { continue };
            let slot_key = format!("{}_{}", cp.category_id, slot);
            let sel_p1 = config.selected_local_parent1.get(&slot_key).copied().unwrap_or(0);
            let sel_p2 = config.selected_rental_parent2.get(&slot_key).map(|s| s.as_str());
            let cached_moe = uma_moe_cache_by_slot.get(&slot_key).map(|v| v.as_slice());

            let mc = ce.card.master.as_ref().unwrap();
            let parents = build_parent_plan(master, affinity, mc, account, cat, ce.style_id, sel_p1, cached_moe, sel_p2);
            let has_clash = style_counts.get(&ce.style_id).copied().unwrap_or(0) > 1;

            let base_surf = mc.get_surface_aptitude(cat);
            let base_dist = mc.get_distance_aptitude(cat);
            let base_st = mc.get_style_aptitude(ce.style_id);
            let eff_surf = base_surf.max(7);
            let eff_dist = base_dist.max(7);
            let eff_st = base_st.max(7);

            let mut evals_by_scen: Vec<ScenarioBuildEval> = Vec::new();
            let mut chosen_idx: Option<usize> = None;
            let mut latest_idx: Option<usize> = None;

            for &sid in &all_scenarios {
                let Some(sc_obj) = master.scenarios.get(&sid).cloned() else { continue };
                let deck = deck_opt.build_best_deck(
                    Some(mc),
                    account,
                    cat,
                    ce.style_id,
                    Some(&sc_obj),
                    Some(&mut deck_pool_cache),
                    true,
                );
                let proj_stats = project_build_stats(
                    Some(mc),
                    ce.card.rarity,
                    Some(&deck),
                    parents.parent_1.as_ref(),
                    parents.selected_rental_parent_2.as_ref(),
                    cat,
                    Some(&sc_obj),
                );
                let proj_wit = proj_stats.get("Wit").copied().unwrap_or(900);
                let rec_skills = build_recommended_skills(master, ce, &deck, &parents, cat, ce.style_id, proj_wit);
                let budget = estimate_skill_budget_count(Some(&deck), Some(&sc_obj), Some(mc));
                let eval_list = evaluate_budgeted_skills(master, &rec_skills, budget, cat, ce.style_id, proj_wit, ce.card.rarity);
                let has_conc = has_concentration_skill(&rec_skills, budget);
                let (extra_pts, extra_procs) = estimate_scenario_bonus_skill_pts(Some(&deck), Some(&sc_obj), proj_wit);

                let bd = compute_runner_score(
                    cat,
                    ce.style_id,
                    eff_surf,
                    eff_dist,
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
                    team_multiplier,
                    extra_pts,
                    extra_procs,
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
                    budget_count: budget,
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
            let u_eval = evaluate_skill(master, mc.unique_skill_id, cat, ce.style_id, win_wit, ce.card.rarity, ce.card.rarity.max(3));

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
                style_id: ce.style_id,
                style_name: style_name_en(ce.style_id).to_string(),
                surface_apt: aptitude_letter(base_surf).to_string(),
                distance_apt: aptitude_letter(base_dist).to_string(),
                style_apt: aptitude_letter(base_st).to_string(),
                growth_summary: format_growth(mc),
                unique_skill_id: mc.unique_skill_id,
                unique_skill_icon_id: u_sk_icon,
                unique_skill_name: ce.unique_name.clone(),
                unique_reliability: (u_eval.effective_proc_prob * 100.0).round(),
                awakening_notes: ce.awakening_notes.clone(),
                awakening_unlock_items: build_locked_awakening_items(master, &ce.card, cat, ce.style_id, win_wit),
                deck: win_deck.clone(),
                parents,
                all_aptitudes: build_all_aptitudes(mc),
                target_stats: build_target_stats(cat, win_scen),
                projected_stats: win_stats.clone(),
                target_skills: collect_target_skills(master, ce, win_deck, cat, ce.style_id),
                recommended_skills: chosen.rec_skills.clone(),
                score_breakdown: chosen.breakdown.clone(),
                expected_tt_score: chosen.breakdown.multiplied_total_pts,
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

        let any_slot0_pinned = pinned.contains_key(&format!("{}_0", cp.category_id));
        if !any_slot0_pinned && cat_runners.len() > 1 {
            cat_runners.sort_by(|a, b| b.expected_tt_score.total_cmp(&a.expected_tt_score));
            for (s, rn) in cat_runners.iter_mut().enumerate() {
                rn.slot_index = s;
                rn.slot_key = format!("{}_{}", cp.category_id, s);
            }
        }

        let mut cat_total = 0.0;
        for (s, rp) in cat_runners.iter_mut().enumerate() {
            rp.is_ace = s == 0;
            if let Some(evals_by_scen) = per_runner_scen_evals.get_mut(&rp.card_id) {
                if rp.is_ace {
                    rp.score_breakdown.ace_bonus_pts = (rp.score_breakdown.base_total_pts * 0.10).round();
                    rp.score_breakdown.multiplied_total_pts =
                        ((rp.score_breakdown.base_total_pts + rp.score_breakdown.ace_bonus_pts) * team_multiplier).round();
                    rp.expected_tt_score = rp.score_breakdown.multiplied_total_pts;
                    for sb in evals_by_scen.iter_mut() {
                        sb.breakdown.ace_bonus_pts = (sb.breakdown.base_total_pts * 0.10).round();
                        sb.breakdown.multiplied_total_pts =
                            ((sb.breakdown.base_total_pts + sb.breakdown.ace_bonus_pts) * team_multiplier).round();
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
            total_base += rp.score_breakdown.base_total_pts + rp.score_breakdown.ace_bonus_pts;
            cat_total += rp.expected_tt_score;
        }

        populate_category_scenario_summary(master, &mut cp, &cat_runners, &all_scenarios, forced_scenario_id);
        if cp.is_previous_scenario_better {
            any_prev_better = true;
        }

        cp.runners = cat_runners;
        cp.total_category_score = cat_total.round();
        total_expected += cp.total_category_score;
        plan.categories.push(cp);
    }

    plan.any_previous_scenario_better = any_prev_better;
    plan.total_expected_tt_score = total_expected.round();
    plan.total_base_score = total_base.round();

    let (current_team, cur_base_total) = build_current_veterans_team(master, account, team_multiplier);
    plan.current_team_tt_score = current_team.total_score;
    plan.current_team = current_team;
    plan.current_base_score = cur_base_total.round();
    plan.upgrade_priorities = build_upgrade_priorities(&plan);
    analyze_friends(account, &mut plan);
    plan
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
    search_scenarios: &[i32],
) -> CandidateEval {
    let mc = oc.master.as_ref().unwrap();
    let mut ev = CandidateEval {
        card: oc.clone(),
        category_index: cat,
        style_id,
        score: 0.0,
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

    for &sid in search_scenarios {
        let Some(sc_obj) = master.scenarios.get(&sid) else { continue };
        let dk_key = ((oc.chara_id as i64) << 24) | ((cat as u32 as i64) << 16) | ((style_id as u32 as i64) << 8) | (sid as u32 as i64);
        if !deck_cache.contains_key(&dk_key) {
            let dk = deck_opt.build_best_deck(Some(mc), account, cat, style_id, Some(sc_obj), Some(deck_pool_cache), false);
            deck_cache.insert(dk_key, dk);
        }
        let deck = deck_cache.get(&dk_key).unwrap();
        let proj_stats = project_build_stats(Some(mc), oc.rarity, Some(deck), p1_opt.as_ref(), None, cat, Some(sc_obj));
        let proj_wit = proj_stats["Wit"];

        let rec_skills = build_recommended_skills(master, &ev, deck, &tmp_parents, cat, style_id, proj_wit);
        let budget = estimate_skill_budget_count(Some(deck), Some(sc_obj), Some(mc));
        let eval_list = evaluate_budgeted_skills(master, &rec_skills, budget, cat, style_id, proj_wit, oc.rarity);
        let has_conc = has_concentration_skill(&rec_skills, budget);
        let (extra_pts, extra_procs) = estimate_scenario_bonus_skill_pts(Some(deck), Some(sc_obj), proj_wit);

        let bd = compute_runner_score(
            cat,
            style_id,
            eff_surf,
            eff_dist,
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
            extra_pts,
            extra_procs,
        );

        let cand_score = bd.base_total_pts + inheritance_tax;
        if cand_score > best_score {
            best_score = cand_score;
            best_wit = proj_wit;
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

fn solve_global_assignment(
    pool: &[[Vec<CandidateEval>; 5]; 5],
    pinned: &HashMap<String, i32>,
    prefer_diversity: bool,
) -> [[Option<CandidateEval>; 3]; 5] {
    let mut result: [[Option<CandidateEval>; 3]; 5] = Default::default();
    let mut used_charas = HashSet::new();
    let mut by_card: HashMap<i32, Vec<&CandidateEval>> = HashMap::new();

    for c in 0..5 {
        for s in 1..=4 {
            for ce in &pool[c][s] {
                by_card.entry(ce.card.card_id).or_default().push(ce);
            }
        }
    }

    for cat in 0..5 {
        let cat_id = CATEGORY_IDS[cat];
        for sl in 0..3 {
            let key = format!("{}_{}", cat_id, sl);
            if let Some(&pin_card_id) = pinned.get(&key) {
                let mut best_pin: Option<&CandidateEval> = None;
                for s in 1..=4 {
                    for ce in &pool[cat][s] {
                        if ce.card.card_id == pin_card_id && best_pin.is_none_or(|b| ce.score > b.score) {
                            best_pin = Some(ce);
                        }
                    }
                }
                if let Some(bp) = best_pin {
                    if !used_charas.contains(&bp.card.chara_id) {
                        used_charas.insert(bp.card.chara_id);
                        result[cat][sl] = Some(bp.clone());
                    }
                }
            }
        }
    }

    let cat_order = [4, 3, 2, 0, 1];
    for _pass in 0..3 {
        for &cat in &cat_order {
            let Some(empty_slot) = (0..3).find(|&k| result[cat][k].is_none()) else { continue };
            let mut used_styles = HashSet::new();
            for k in 0..3 {
                if let Some(r) = &result[cat][k] {
                    used_styles.insert(r.style_id);
                }
            }
            let mut best: Option<&CandidateEval> = None;
            let mut best_val = f64::NEG_INFINITY;
            for s in 1..=4 {
                let pen = if prefer_diversity && used_styles.contains(&s) { 1500.0 } else { 0.0 };
                for ce in &pool[cat][s as usize] {
                    if used_charas.contains(&ce.card.chara_id) {
                        continue;
                    }
                    let val = ce.score - pen;
                    if val > best_val {
                        best_val = val;
                        best = Some(ce);
                    }
                }
            }
            if let Some(b) = best {
                used_charas.insert(b.card.chara_id);
                result[cat][empty_slot] = Some(b.clone());
            }
        }
    }

    // Coordinate local improvement swaps + unassigned upgrades
    let mut improved = true;
    let mut guard = 0;
    while improved && guard < 40 {
        improved = false;
        guard += 1;
        let cur_total = objective(&result, prefer_diversity);

        for c1 in 0..5 {
            for s1 in 0..3 {
                let key1 = format!("{}_{}", CATEGORY_IDS[c1], s1);
                if pinned.contains_key(&key1) {
                    continue;
                }
                for c2 in c1..5 {
                    for s2 in 0..3 {
                        if c1 == c2 && s2 <= s1 {
                            continue;
                        }
                        let key2 = format!("{}_{}", CATEGORY_IDS[c2], s2);
                        if pinned.contains_key(&key2) {
                            continue;
                        }
                        let (Some(orig1), Some(orig2)) = (result[c1][s1].clone(), result[c2][s2].clone()) else {
                            continue;
                        };
                        let alt1 = find_best_style_for_card_in_cat(pool, orig2.card.card_id, c1, &result[c1], s1, prefer_diversity);
                        let alt2 = find_best_style_for_card_in_cat(pool, orig1.card.card_id, c2, &result[c2], s2, prefer_diversity);
                        if let (Some(a1), Some(a2)) = (alt1, alt2) {
                            result[c1][s1] = Some(a1);
                            result[c2][s2] = Some(a2);
                            let new_total = objective(&result, prefer_diversity);
                            if new_total > cur_total + 1.0 {
                                improved = true;
                                break;
                            } else {
                                result[c1][s1] = Some(orig1);
                                result[c2][s2] = Some(orig2);
                            }
                        }
                    }
                    if improved {
                        break;
                    }
                }
                if improved {
                    break;
                }
            }
            if improved {
                break;
            }
        }

        if !improved {
            for (cid, card_cands) in &by_card {
                let _ = cid;
                let chara_id = card_cands[0].card.chara_id;
                if used_charas.contains(&chara_id) {
                    continue;
                }
                for c in 0..5 {
                    for sl in 0..3 {
                        let key = format!("{}_{}", CATEGORY_IDS[c], sl);
                        if pinned.contains_key(&key) {
                            continue;
                        }
                        let Some(orig) = result[c][sl].clone() else { continue };
                        let Some(cand) = find_best_style_for_card_in_cat(pool, card_cands[0].card.card_id, c, &result[c], sl, prefer_diversity) else {
                            continue;
                        };
                        result[c][sl] = Some(cand);
                        let nt = objective(&result, prefer_diversity);
                        if nt > cur_total + 1.0 {
                            used_charas.remove(&orig.card.chara_id);
                            used_charas.insert(chara_id);
                            improved = true;
                            break;
                        } else {
                            result[c][sl] = Some(orig);
                        }
                    }
                    if improved {
                        break;
                    }
                }
                if improved {
                    break;
                }
            }
        }
    }

    result
}

fn find_best_style_for_card_in_cat(
    pool: &[[Vec<CandidateEval>; 5]; 5],
    card_id: i32,
    cat: usize,
    row: &[Option<CandidateEval>; 3],
    replace_slot: usize,
    prefer_diversity: bool,
) -> Option<CandidateEval> {
    let mut other_styles = HashSet::new();
    for (k, r) in row.iter().enumerate() {
        if k != replace_slot {
            if let Some(ce) = r {
                other_styles.insert(ce.style_id);
            }
        }
    }
    let mut best: Option<CandidateEval> = None;
    let mut best_val = f64::NEG_INFINITY;
    for s in 1..=4 {
        let pen = if prefer_diversity && other_styles.contains(&s) { 1500.0 } else { 0.0 };
        for ce in &pool[cat][s as usize] {
            if ce.card.card_id == card_id {
                let v = ce.score - pen;
                if v > best_val {
                    best_val = v;
                    best = Some(ce.clone());
                }
            }
        }
    }
    best
}

fn objective(grid: &[[Option<CandidateEval>; 3]; 5], prefer_diversity: bool) -> f64 {
    let mut total = 0.0;
    for row in grid {
        let mut styles = HashSet::new();
        for ce in row.iter().flatten() {
            total += ce.score;
            if prefer_diversity && !styles.insert(ce.style_id) {
                total -= 1500.0;
            }
        }
    }
    total
}

fn build_current_veterans_team(master: &MasterData, account: &AccountData, team_multiplier: f64) -> (CurrentTeamPlan, f64) {
    let mut ct = CurrentTeamPlan::default();
    if account.veterans.is_empty() {
        return (ct, 0.0);
    }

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
                vpool[cat][st as usize].push(score_veteran(master, v, cat, st, surf, dist, st_apt, false, false, team_multiplier));
            }
        }
    }

    let mut chosen: [[Option<VetEval<'_>>; 3]; 5] = Default::default();
    let mut used_charas = HashSet::new();
    let order = [4, 3, 2, 0, 1];
    for _pass in 0..3 {
        for &cat in &order {
            let Some(sl) = (0..3).find(|&k| chosen[cat][k].is_none()) else { continue };
            let mut used_styles = HashSet::new();
            for k in 0..3 {
                if let Some(ve) = &chosen[cat][k] {
                    used_styles.insert(ve.style_id);
                }
            }
            let mut best: Option<VetEval<'_>> = None;
            let mut best_val = f64::NEG_INFINITY;
            for s in 1..=4 {
                let pen = if used_styles.contains(&s) { 1500.0 } else { 0.0 };
                for ve in &vpool[cat][s as usize] {
                    if used_charas.contains(&ve.vet.chara_id) {
                        continue;
                    }
                    if ve.score - pen > best_val {
                        best_val = ve.score - pen;
                        best = Some(ve.clone());
                    }
                }
            }
            if let Some(b) = best {
                used_charas.insert(b.vet.chara_id);
                chosen[cat][sl] = Some(b);
            }
        }
    }

    let mut grand_total = 0.0;
    let mut total_base_score = 0.0;
    for cat in 0..5 {
        let mut style_counts: HashMap<i32, i32> = HashMap::new();
        for sl in 0..3 {
            if let Some(ve) = &chosen[cat][sl] {
                *style_counts.entry(ve.style_id).or_insert(0) += 1;
            }
        }
        let mut list: Vec<CurrentRunnerEntry> = Vec::new();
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
            let final_ve = score_veteran(master, v, cat, ve.style_id, surf, dist, st_apt, has_clash, false, team_multiplier);
            list.push(CurrentRunnerEntry {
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
                estimated_tt_score: final_ve.breakdown.multiplied_total_pts,
                score_breakdown: final_ve.breakdown,
                warnings: final_ve.warnings,
                ..Default::default()
            });
        }
        list.sort_by(|a, b| b.estimated_tt_score.total_cmp(&a.estimated_tt_score));
        let mut cat_sum = 0.0;
        for (s, e) in list.iter_mut().enumerate() {
            e.slot_index = s;
            e.slot_key = format!("{}_{}", CATEGORY_IDS[cat], s);
            e.is_ace = s == 0;
            if e.is_ace {
                e.score_breakdown.ace_bonus_pts = (e.score_breakdown.base_total_pts * 0.10).round();
                e.score_breakdown.multiplied_total_pts =
                    ((e.score_breakdown.base_total_pts + e.score_breakdown.ace_bonus_pts) * team_multiplier).round();
                e.estimated_tt_score = e.score_breakdown.multiplied_total_pts;
            }
            total_base_score += e.score_breakdown.base_total_pts + e.score_breakdown.ace_bonus_pts;
            cat_sum += e.estimated_tt_score;
        }
        grand_total += cat_sum.round();
        ct.categories.push(CategoryPlanLite {
            category_index: cat,
            category_id: CATEGORY_IDS[cat].to_string(),
            category_name_ru: i18n::category_name(cat),
            runners: list,
            total_category_score: cat_sum.round(),
        });
    }
    ct.total_score = grand_total.round();
    (ct, total_base_score)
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

    for &sk_id in &v.skill_ids {
        let lv = v.skill_levels.get(&sk_id).copied().unwrap_or(1);
        let se = evaluate_skill(master, sk_id, cat, style_id, v.wiz, v.rarity, lv);
        if se.is_concentration {
            has_conc = true;
        }
        evals.push(se);
    }

    let bd = compute_runner_score(
        cat, style_id, surf, dist, st_apt, v.speed, v.stamina, v.power, v.guts, v.wiz, &evals, has_conc, has_clash, is_ace,
        team_multiplier, 0.0, 0.0,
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
    let mut result = Vec::new();
    let mut seen_ids = HashSet::new();
    let rarity = ce.card.rarity;
    let u_lv = rarity.max(3);

    if let Some(mc) = &ce.card.master {
        if mc.unique_skill_id > 0 {
            let src = i18n::t("opt.skill_src_own_unique");
            add_skill_item(master, &mut result, &mut seen_ids, mc.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, u_lv, true, true);
        }
    }
    if let Some(p1) = &parents.parent_1 {
        if let Some(p1_card) = master.cards.get(&p1.card_id) {
            if p1_card.unique_skill_id > 0 {
                let src = i18n::t("opt.skill_src_p1_unique");
                add_skill_item(master, &mut result, &mut seen_ids, p1_card.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, 1, false, false);
            }
        }
    }
    if let Some(p2) = &parents.selected_rental_parent_2 {
        if let Some(p2_card) = master.cards.get(&p2.main_card_id) {
            if p2_card.unique_skill_id > 0 {
                let src = i18n::t("opt.skill_src_p2_unique");
                add_skill_item(master, &mut result, &mut seen_ids, p2_card.unique_skill_id, "rainbow", &src, false, cat, style_id, wit, rarity, 1, false, false);
            }
        }
    }

    let mut evolved_ranks = HashSet::new();
    if let Some(mc) = &ce.card.master {
        for ev in &mc.evolved_skills {
            let locked = ev.need_rank > ce.card.talent_level;
            let before = result.len();
            let src = i18n::tf("opt.skill_src_evo", &[&ev.need_rank.to_string()]);
            add_skill_item(master, &mut result, &mut seen_ids, ev.skill_id, "pink", &src, locked, cat, style_id, wit, rarity, 1, false, false);
            if result.len() > before && !locked {
                evolved_ranks.insert(ev.need_rank);
            }
        }
    }

    let mut gold_pool = Vec::new();
    let mut white_pool = Vec::new();

    if let Some(mc) = &ce.card.master {
        for aw in &mc.awakening_skills {
            let is_gold = master.skills.get(&aw.skill_id).is_some_and(|s| s.rarity == 2);
            if is_gold && evolved_ranks.contains(&aw.need_rank) {
                continue;
            }
            let locked = aw.need_rank > ce.card.talent_level;
            let dest = if is_gold { &mut gold_pool } else { &mut white_pool };
            let src = i18n::tf("opt.skill_src_awake", &[&aw.need_rank.to_string()]);
            add_skill_item(master, dest, &mut seen_ids, aw.skill_id, if is_gold { "gold" } else { "white" }, &src, locked, cat, style_id, wit, rarity, 1, false, false);
        }
    }

    for dc in &deck.cards {
        let Some(msc) = master.support_cards.get(&dc.support_card_id) else { continue };
        for &sk_id in &msc.event_skill_ids {
            let src = i18n::tf("opt.skill_src_event", &[&short_card_name(&dc.name)]);
            add_skill_item(master, &mut gold_pool, &mut seen_ids, sk_id, "gold", &src, false, cat, style_id, wit, rarity, 1, false, false);
        }
        for &sk_id in &msc.hint_skill_ids {
            let is_gold = master.skills.get(&sk_id).is_some_and(|s| s.rarity == 2);
            let dest = if is_gold { &mut gold_pool } else { &mut white_pool };
            let src = i18n::tf("opt.skill_src_hint", &[&short_card_name(&dc.name)]);
            add_skill_item(master, dest, &mut seen_ids, sk_id, if is_gold { "gold" } else { "white" }, &src, false, cat, style_id, wit, rarity, 1, false, false);
        }
    }

    gold_pool.sort_by(|a, b| b.expected_tt_score.cmp(&a.expected_tt_score));
    white_pool.sort_by(|a, b| b.expected_tt_score.cmp(&a.expected_tt_score));
    result.extend(gold_pool);
    for w in white_pool {
        if result.len() >= 24 {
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

fn evaluate_budgeted_skills(
    master: &MasterData,
    rec_skills: &[RecommendedSkillItem],
    sp_budget_count: i32,
    cat: usize,
    style_id: i32,
    wit: i32,
    chara_rarity: i32,
) -> Vec<SkillEvaluation> {
    let mut evals = Vec::new();
    let mut bought = 0;
    for sk in rec_skills {
        if sk.is_locked {
            continue;
        }
        let is_free_own = sk.is_own_unique;
        if !is_free_own {
            if bought >= sp_budget_count {
                continue;
            }
            bought += 1;
        }
        let lv = if is_free_own { chara_rarity.max(3) } else { 1 };
        let ev = evaluate_skill(master, sk.skill_id, cat, style_id, wit, chara_rarity, lv);
        if ev.is_compatible {
            evals.push(ev);
        }
    }
    evals
}

fn has_concentration_skill(rec_skills: &[RecommendedSkillItem], sp_budget_count: i32) -> bool {
    let mut bought = 0;
    for sk in rec_skills {
        if sk.is_locked {
            continue;
        }
        if !sk.is_own_unique {
            if bought >= sp_budget_count {
                continue;
            }
            bought += 1;
        }
        let low = sk.name.to_lowercase();
        if low.contains("concentration") || low.contains("focus") {
            return true;
        }
    }
    false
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
