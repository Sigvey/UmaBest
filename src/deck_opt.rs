use crate::i18n;
use crate::master_db::compute_support_effects;
use crate::models::*;
use crate::score_engine::{compute_runner_score, estimate_runner_rank_score};
use crate::skill_desc::populate_skill_item;
use crate::skill_eval::{evaluate_skill_default, SkillEvaluation};
use crate::training_sim::{simulate_career, SimCard};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub struct PreparedSupportCard {
    pub entry: DeckCardEntry,
    pub sim: SimCard,
    pub intrinsic_power: f64,
    pub compat_skills: Vec<SkillEvaluation>,
    pub recovery_power: f64,
    pub is_scen_link: bool,
}

#[derive(Clone, Default)]
pub struct BaseDeckPool {
    pub owned: Vec<PreparedSupportCard>,
    pub borrow: Vec<PreparedSupportCard>,
}

pub struct SupportDeckOptimizer<'a> {
    master: &'a MasterData,
    borrow_pool: Vec<&'a MasterSupportCard>,
    borrow_mlb_stats: HashMap<i32, ComputedSupportStats>,
}

impl<'a> SupportDeckOptimizer<'a> {
    pub fn new(master: &'a MasterData) -> Self {
        let mut borrow_pool = Vec::new();
        let mut borrow_mlb_stats = HashMap::new();
        for msc in master.support_cards.values() {
            if msc.rarity == 3 {
                borrow_mlb_stats.insert(msc.support_card_id, compute_support_effects(msc, 50));
                borrow_pool.push(msc);
            }
        }
        Self {
            master,
            borrow_pool,
            borrow_mlb_stats,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_best_deck_with_mode(
        &self,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        account: &AccountData,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        pool_cache: Option<&mut HashMap<i64, BaseDeckPool>>,
        populate_skills: bool,
        thorough: bool,
    ) -> SupportDeckPlan {
        let resolved_scen = scen.or_else(|| self.master.get_scenario(self.master.latest_scenario_id));
        let sid = resolved_scen.map(|s| s.scenario_id).unwrap_or(5);

        let mut plan = SupportDeckPlan {
            scenario_id: sid,
            scenario_name: resolved_scen
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "Grand Masters".to_string()),
            scenario_short_name: resolved_scen
                .map(|s| s.short_name.clone())
                .unwrap_or_else(|| "Grand Masters".to_string()),
            is_previous_scenario: resolved_scen.map(|s| !s.is_latest).unwrap_or(false),
            ..Default::default()
        };

        if account.owned_supports.is_empty() {
            plan.deck_pattern = i18n::t("deck.no_supports");
            return plan;
        }

        let pool_key = ((cat_index as i64) << 16) | ((style_id as u32 as i64) << 8) | (sid as u32 as i64);
        let computed_pool: BaseDeckPool;
        let base_pool_ref: &BaseDeckPool = if let Some(cache) = pool_cache {
            if !cache.contains_key(&pool_key) {
                let bp = self.build_base_pool(account, cat_index, style_id, resolved_scen);
                cache.insert(pool_key, bp);
            }
            cache.get(&pool_key).unwrap()
        } else {
            computed_pool = self.build_base_pool(account, cat_index, style_id, resolved_scen);
            &computed_pool
        };

        let trainee_chara = trainee.map(|t| t.chara_id).unwrap_or(0);
        let owned_shortlist = build_equal_footing_owned_shortlist(&base_pool_ref.owned, trainee_chara, cat_index);
        let borrow_shortlist = build_equal_footing_borrow_shortlist(&base_pool_ref.borrow, trainee_chara, if thorough { 3 } else { 2 });

        let trainee_skill_evals = collect_trainee_compat_skills(self.master, trainee, cat_index, style_id);
        let default_blue_sparks = default_sparks_for_cat(cat_index);

        let mut global_best_obj = f64::NEG_INFINITY;
        let mut global_best_owned: Vec<usize> = Vec::new();
        let mut global_best_borrow: Option<usize> = None;

        if borrow_shortlist.is_empty() {
            let seeds = generate_diverse_seeds(&owned_shortlist, None, cat_index);
            for seed in seeds {
                if seed.len() < 5 {
                    continue;
                }
                let (deck_idx, obj) = self.optimize_deck_from_seed(
                    seed,
                    &owned_shortlist,
                    None,
                    trainee,
                    trainee_rarity,
                    default_blue_sparks,
                    cat_index,
                    style_id,
                    resolved_scen,
                    &trainee_skill_evals,
                    thorough,
                );
                if obj > global_best_obj {
                    global_best_obj = obj;
                    global_best_owned = deck_idx;
                    global_best_borrow = None;
                }
            }
        } else {
            for &b_idx in &borrow_shortlist {
                let b_card = &base_pool_ref.borrow[b_idx];
                let seeds = generate_diverse_seeds(&owned_shortlist, Some(b_card), cat_index);
                let mut best_for_borrow: Option<(Vec<usize>, f64)> = None;
                for seed in seeds {
                    if seed.len() < 5 {
                        continue;
                    }
                    let (deck_idx, obj) = self.optimize_deck_from_seed(
                        seed,
                        &owned_shortlist,
                        Some(b_card),
                        trainee,
                        trainee_rarity,
                        default_blue_sparks,
                        cat_index,
                        style_id,
                        resolved_scen,
                        &trainee_skill_evals,
                        false,
                    );
                    if best_for_borrow.as_ref().is_none_or(|b| obj > b.1) {
                        best_for_borrow = Some((deck_idx, obj));
                    }
                }
                if let Some((mut deck_idx, mut obj)) = best_for_borrow {
                    if thorough {
                        (deck_idx, obj) = self.run_2swap(
                            deck_idx,
                            obj,
                            &owned_shortlist,
                            Some(b_card),
                            trainee,
                            trainee_rarity,
                            default_blue_sparks,
                            cat_index,
                            style_id,
                            resolved_scen,
                            &trainee_skill_evals,
                        );
                    }
                    if obj > global_best_obj {
                        global_best_obj = obj;
                        global_best_owned = deck_idx;
                        global_best_borrow = Some(b_idx);
                    }
                }
            }
        }

        let mut best_six: Vec<DeckCardEntry> = global_best_owned
            .iter()
            .map(|&i| owned_shortlist[i].entry.clone())
            .collect();
        let best_borrow_entry = global_best_borrow.map(|bi| base_pool_ref.borrow[bi].entry.clone());
        if let Some(bb) = &best_borrow_entry {
            best_six.push(bb.clone());
        }

        // Fallback if account has fewer than 5 unique owned supports
        if best_six.len() < 6 {
            let mut used_ids: HashSet<i32> = best_six.iter().map(|c| c.support_card_id).collect();
            for p in &base_pool_ref.owned {
                if best_six.len() >= 6 {
                    break;
                }
                if used_ids.insert(p.entry.support_card_id) {
                    best_six.push(p.entry.clone());
                }
            }
        }

        best_six.sort_by(|a, b| {
            if a.is_borrow != b.is_borrow {
                a.is_borrow.cmp(&b.is_borrow)
            } else {
                b.score.total_cmp(&a.score)
            }
        });

        let mut total_rb = 0;
        let mut bonus_notes: Vec<String> = Vec::new();
        for c in &mut best_six {
            total_rb += c.race_bonus;
            if populate_skills {
                if let Some(msc) = self.master.support_cards.get(&c.support_card_id) {
                    self.populate_deck_card_skills(c, msc, cat_index, style_id);
                }
            }
            if !c.scenario_bonus_note.is_empty() {
                let tag = if c.is_borrow {
                    format!("{} (Borrow)", c.scenario_bonus_note)
                } else {
                    i18n::tf("deck.own_bonus_fmt", &[&c.scenario_bonus_note, &c.limit_break.to_string()])
                };
                if !bonus_notes.contains(&tag) {
                    bonus_notes.push(tag);
                }
            }
        }

        let mut total_score = 0.0;
        let mut counts: HashMap<&str, i32> = HashMap::new();
        let mut owned_cnt = 0;
        for c in &best_six {
            total_score += c.score;
            if !c.is_borrow {
                owned_cnt += 1;
            }
            let key = match c.type_name.as_str() {
                "Speed" => "Speed",
                "Stamina" => "Stamina",
                "Power" => "Power",
                "Wit" => "Wit",
                "Pal" => "Pal",
                "Group" => "Group",
                "Guts" => "Guts",
                _ => "Other",
            };
            *counts.entry(key).or_insert(0) += 1;
        }

        let pat: Vec<String> = ["Speed", "Stamina", "Power", "Guts", "Wit", "Pal", "Group"]
            .iter()
            .filter_map(|&k| counts.get(k).filter(|&&v| v > 0).map(|v| format!("{} {}", v, k)))
            .collect();

        if let (Some(t), Some(sc)) = (trainee, resolved_scen) {
            if sc.link_chara_ids.contains(&t.chara_id) {
                bonus_notes.push(i18n::tf("deck.link_trainee", &[&t.chara_name]));
            }
        }
        if sid == 4 {
            bonus_notes.push(i18n::tf("deck.total_rb", &[&total_rb.to_string()]));
        } else if total_rb > 0 {
            bonus_notes.push(format!("Race Bonus: +{}%", total_rb));
        }

        plan.cards = best_six;
        plan.borrow_card = best_borrow_entry;
        plan.total_race_bonus = total_rb;
        plan.owned_count = owned_cnt;
        plan.deck_score = (total_score * 10.0).round() / 10.0;
        plan.deck_pattern = pat.join(" / ");
        plan.scenario_bonus_summary = bonus_notes.join(" · ");
        plan
    }

    #[allow(clippy::too_many_arguments)]
    fn optimize_deck_from_seed(
        &self,
        mut cur: Vec<usize>,
        owned: &[&PreparedSupportCard],
        borrow: Option<&PreparedSupportCard>,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks: [f64; 5],
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[SkillEvaluation],
        do_2swap: bool,
    ) -> (Vec<usize>, f64) {
        let mut cur_obj = self.evaluate_deck_objective(&cur, owned, borrow, trainee, trainee_rarity, blue_sparks, cat_index, style_id, scen, trainee_skills);
        let trainee_chara = trainee.map(|t| t.chara_id).unwrap_or(0);
        let borrow_chara = borrow.map(|b| b.entry.chara_id).unwrap_or(0);

        for _pass in 0..4 {
            let mut improved = false;
            for pos in 0..cur.len() {
                let orig_idx = cur[pos];
                let mut best_swap = orig_idx;
                let mut best_swap_obj = cur_obj;

                for (cand_idx, cand) in owned.iter().enumerate() {
                    if cur.contains(&cand_idx) {
                        continue;
                    }
                    let cid = cand.entry.chara_id;
                    if cid > 0 && (cid == trainee_chara || cid == borrow_chara) {
                        continue;
                    }
                    if cid > 0
                        && cur
                            .iter()
                            .enumerate()
                            .any(|(k, &oi)| k != pos && owned[oi].entry.chara_id == cid)
                    {
                        continue;
                    }
                    cur[pos] = cand_idx;
                    let obj = self.evaluate_deck_objective(&cur, owned, borrow, trainee, trainee_rarity, blue_sparks, cat_index, style_id, scen, trainee_skills);
                    if obj > best_swap_obj + 2.0 {
                        best_swap_obj = obj;
                        best_swap = cand_idx;
                    }
                }
                cur[pos] = best_swap;
                if best_swap != orig_idx {
                    cur_obj = best_swap_obj;
                    improved = true;
                }
            }
            if !improved {
                break;
            }
        }

        if do_2swap {
            (cur, cur_obj) = self.run_2swap(cur, cur_obj, owned, borrow, trainee, trainee_rarity, blue_sparks, cat_index, style_id, scen, trainee_skills);
        }

        (cur, cur_obj)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_2swap(
        &self,
        mut cur: Vec<usize>,
        mut cur_obj: f64,
        owned: &[&PreparedSupportCard],
        borrow: Option<&PreparedSupportCard>,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks: [f64; 5],
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[SkillEvaluation],
    ) -> (Vec<usize>, f64) {
        if cur.len() < 5 || owned.len() < 7 {
            return (cur, cur_obj);
        }
        let trainee_chara = trainee.map(|t| t.chara_id).unwrap_or(0);
        let borrow_chara = borrow.map(|b| b.entry.chara_id).unwrap_or(0);

        // Candidate pairs from unused shortlist cards (especially same-type pairs for rainbow synergy!)
        let mut unused: Vec<usize> = (0..owned.len()).filter(|i| !cur.contains(i)).collect();
        unused.sort_by(|&a, &b| owned[b].intrinsic_power.total_cmp(&owned[a].intrinsic_power));
        unused.truncate(12);

        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for i in 0..unused.len() {
            for j in (i + 1)..unused.len() {
                let ui = unused[i];
                let uj = unused[j];
                let ci = owned[ui].entry.chara_id;
                let cj = owned[uj].entry.chara_id;
                if ci > 0 && ci == cj {
                    continue;
                }
                // Include all same-type pairs (Guts+Guts, Speed+Speed, Wit+Wit, etc.) + top mixed pairs
                if owned[ui].sim.type_idx == owned[uj].sim.type_idx || pairs.len() < 28 {
                    pairs.push((ui, uj));
                }
            }
        }
        pairs.truncate(36);

        for p1 in 0..cur.len() {
            for p2 in (p1 + 1)..cur.len() {
                let orig1 = cur[p1];
                let orig2 = cur[p2];
                for &(n1, n2) in &pairs {
                    let c1 = owned[n1].entry.chara_id;
                    let c2 = owned[n2].entry.chara_id;
                    if (c1 > 0 && (c1 == trainee_chara || c1 == borrow_chara))
                        || (c2 > 0 && (c2 == trainee_chara || c2 == borrow_chara))
                    {
                        continue;
                    }
                    let conflict = cur.iter().enumerate().any(|(k, &oi)| {
                        k != p1 && k != p2 && owned[oi].entry.chara_id > 0 && (owned[oi].entry.chara_id == c1 || owned[oi].entry.chara_id == c2)
                    });
                    if conflict {
                        continue;
                    }
                    cur[p1] = n1;
                    cur[p2] = n2;
                    let obj = self.evaluate_deck_objective(&cur, owned, borrow, trainee, trainee_rarity, blue_sparks, cat_index, style_id, scen, trainee_skills);
                    if obj > cur_obj + 8.0 {
                        cur_obj = obj;
                        return self.run_2swap(cur, cur_obj, owned, borrow, trainee, trainee_rarity, blue_sparks, cat_index, style_id, scen, trainee_skills);
                    }
                }
                cur[p1] = orig1;
                cur[p2] = orig2;
            }
        }
        (cur, cur_obj)
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_deck_objective(
        &self,
        owned_idx: &[usize],
        owned: &[&PreparedSupportCard],
        borrow: Option<&PreparedSupportCard>,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks: [f64; 5],
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[SkillEvaluation],
    ) -> f64 {
        let mut sim_cards: Vec<SimCard> = Vec::with_capacity(6);
        let mut rec_power = 0.0;
        let mut scen_link_bonus = 0.0;
        for &i in owned_idx {
            let p = owned[i];
            sim_cards.push(p.sim);
            rec_power += p.recovery_power;
            if p.is_scen_link {
                scen_link_bonus += 45.0;
            }
        }
        if let Some(b) = borrow {
            sim_cards.push(b.sim);
            rec_power += b.recovery_power;
            if b.is_scen_link {
                scen_link_bonus += 45.0;
            }
        }

        let sim_res = simulate_career(&sim_cards, trainee, trainee_rarity, blue_sparks, cat_index, scen, rec_power);

        // Fast SP-knapsack over compatible skills of these 6 cards + trainee skills
        let hint_disc = if sim_res.avg_hint_levels >= 3.5 {
            0.70
        } else if sim_res.avg_hint_levels >= 2.0 {
            0.78
        } else {
            0.86
        };
        let mut skill_cands: Vec<&SkillEvaluation> = Vec::with_capacity(48);
        for se in trainee_skills {
            skill_cands.push(se);
        }
        for &i in owned_idx {
            for se in &owned[i].compat_skills {
                skill_cands.push(se);
            }
        }
        if let Some(b) = borrow {
            for se in &b.compat_skills {
                skill_cands.push(se);
            }
        }
        skill_cands.sort_by(|a, b| b.tt_per_100_sp.total_cmp(&a.tt_per_100_sp));

        let mut chosen_evals: Vec<SkillEvaluation> = Vec::with_capacity(20);
        let mut seen_ids: HashSet<i32> = HashSet::new();
        let mut spent = 0_i32;
        for se in skill_cands {
            if !seen_ids.insert(se.skill_id) {
                continue;
            }
            if se.is_native_unique {
                chosen_evals.push(se.clone());
                continue;
            }
            if se.is_sp_trap {
                continue;
            }
            let cost = ((se.total_sp_cost.max(100) as f64) * hint_disc).round() as i32;
            if spent + cost > sim_res.sp_budget {
                continue;
            }
            spent += cost;
            chosen_evals.push(se.clone());
        }

        let has_conc = chosen_evals.iter().any(|e| e.is_concentration);
        let (surf_apt, dist_apt, st_apt) = if let Some(mc) = trainee {
            (
                mc.get_surface_aptitude(cat_index).max(7),
                mc.get_distance_aptitude(cat_index).max(7),
                mc.get_style_aptitude(style_id).max(7),
            )
        } else {
            (7, 7, 7)
        };

        let bd = compute_runner_score(
            cat_index,
            style_id,
            surf_apt,
            dist_apt,
            st_apt,
            sim_res.stats[0],
            sim_res.stats[1],
            sim_res.stats[2],
            sim_res.stats[3],
            sim_res.stats[4],
            &chosen_evals,
            has_conc,
            false,
            false,
            1.0,
            0.0,
            0.0,
        );

        let mut stat_map = HashMap::new();
        stat_map.insert("Speed".into(), sim_res.stats[0]);
        stat_map.insert("Stamina".into(), sim_res.stats[1]);
        stat_map.insert("Power".into(), sim_res.stats[2]);
        stat_map.insert("Guts".into(), sim_res.stats[3]);
        stat_map.insert("Wit".into(), sim_res.stats[4]);
        let rank_score = estimate_runner_rank_score(self.master, &stat_map, &chosen_evals, trainee_rarity, trainee_rarity.max(3));

        let friend_nudge = if borrow.is_some_and(|b| b.entry.borrow_in_friends) { 60.0 } else { 0.0 };
        bd.base_total_pts + (rank_score as f64) * 0.08 + scen_link_bonus + friend_nudge
    }

    fn build_base_pool(
        &self,
        account: &AccountData,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
    ) -> BaseDeckPool {
        let mut pool = BaseDeckPool::default();
        for osc in &account.owned_supports {
            let eval_lv = osc.level.max(osc.max_level);
            let p = self.prepare_card(&osc.master, &osc.stats, osc.limit_break, eval_lv, false, cat_index, style_id, scen);
            pool.owned.push(p);
        }
        for &msc in &self.borrow_pool {
            if let Some(owned) = account.owned_support_by_id.get(&msc.support_card_id) {
                if owned.limit_break >= 4 {
                    continue;
                }
            }
            let mlb_stats = self.borrow_mlb_stats.get(&msc.support_card_id).unwrap();
            let mut p = self.prepare_card(msc, mlb_stats, 4, 50, true, cat_index, style_id, scen);
            attach_borrow_friends(&mut p.entry, account);
            pool.borrow.push(p);
        }
        pool
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_card(
        &self,
        msc: &MasterSupportCard,
        s: &ComputedSupportStats,
        lb: i32,
        level: i32,
        is_borrow: bool,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
    ) -> PreparedSupportCard {
        let sid = scen.map(|x| x.scenario_id).unwrap_or(5);
        let tn = msc.type_name();
        let sc_id = msc.support_card_id;

        // Scenario link detection (no arbitrary cross-type bias!)
        let mut scen_note = String::new();
        let mut is_scen_link = false;
        if let Some(sc) = scen {
            if sc.link_support_card_ids.contains(&sc_id) {
                is_scen_link = true;
                scen_note = match sid {
                    5 => i18n::t("deck.link_gm"),
                    3 => {
                        if sc_id == 30052 {
                            i18n::t("deck.link_gc")
                        } else {
                            i18n::t("deck.link_gc_r")
                        }
                    }
                    2 => {
                        if sc_id == 30036 {
                            i18n::t("deck.link_uc")
                        } else {
                            i18n::t("deck.link_uc_r")
                        }
                    }
                    _ => i18n::t("deck.link_ura"),
                };
            } else if sc.link_chara_ids.contains(&msc.chara_id) {
                is_scen_link = true;
                if sid == 3 {
                    scen_note = i18n::t("deck.link_gc_chara");
                } else if sid == 2 {
                    scen_note = i18n::t("deck.link_uc_chara");
                }
            }
        }
        if sid == 4 && s.race_bonus >= 10.0 && scen_note.is_empty() {
            scen_note = format!("Race Bonus +{}% (Trackblazer)", s.race_bonus as i32);
        }

        // Precompute compatible skill list and value purely from GameTora events + master.mdb hints
        let mut compat_skills: Vec<SkillEvaluation> = Vec::new();
        let mut seen = HashSet::new();
        let mut skill_val = 0.0;
        let mut rec_power = 0.0;
        for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
            if !seen.insert(sk_id) {
                continue;
            }
            let ev = evaluate_skill_default(self.master, sk_id, cat_index, style_id);
            if !ev.is_compatible || ev.is_sp_trap {
                continue;
            }
            let is_evt = msc.event_skill_ids.contains(&sk_id);
            let w = if is_evt {
                if ev.is_gold_or_evolved { 0.018 } else { 0.008 }
            } else {
                0.007
            };
            skill_val += ev.expected_tt_score * w * (ev.tt_per_100_sp / 300.0).clamp(0.75, 1.35);
            if ev.is_recovery {
                rec_power += if ev.is_gold_or_evolved { 140.0 } else { 55.0 };
            }
            compat_skills.push(ev);
        }

        // Intrinsic first-principles card score (equal across types!)
        let intrinsic_power = compute_card_intrinsic_score(s, sid, is_scen_link, lb, skill_val);

        let mut stat_bonuses = Vec::new();
        if s.speed_bonus > 0.0 { stat_bonuses.push(format!("Spd +{}", s.speed_bonus as i32)); }
        if s.stamina_bonus > 0.0 { stat_bonuses.push(format!("Sta +{}", s.stamina_bonus as i32)); }
        if s.power_bonus > 0.0 { stat_bonuses.push(format!("Pow +{}", s.power_bonus as i32)); }
        if s.guts_bonus > 0.0 { stat_bonuses.push(format!("Gut +{}", s.guts_bonus as i32)); }
        if s.wit_bonus > 0.0 { stat_bonuses.push(format!("Wit +{}", s.wit_bonus as i32)); }

        let reason = if !msc.curated_role_note.is_empty() {
            if msc.curated_role_note.starts_with("curated.") {
                i18n::t(&msc.curated_role_note)
            } else {
                msc.curated_role_note.clone()
            }
        } else {
            format!(
                "{} Lv{} (LB{}), Friend +{}%, TE +{}%, Spec {}",
                tn, level, lb, s.friendship_bonus as i32, s.training_eff as i32, s.specialty_priority as i32
            )
        };

        let init_stats_sum = (s.init_speed + s.init_stamina + s.init_power + s.init_guts + s.init_wit).round() as i32;
        let entry = DeckCardEntry {
            support_card_id: msc.support_card_id,
            chara_id: msc.chara_id,
            name: msc.full_name.clone(),
            type_name: tn.to_string(),
            rarity_label: rarity_label(msc.rarity).to_string(),
            limit_break: lb,
            level,
            is_borrow,
            score: (intrinsic_power * 10.0).round() / 10.0,
            friendship_bonus: s.friendship_bonus as i32,
            training_eff: s.training_eff as i32,
            mood_effect: s.mood_effect as i32,
            specialty_priority: s.specialty_priority as i32,
            race_bonus: s.race_bonus as i32,
            skill_point_bonus: s.skill_point_bonus as i32,
            hint_levels: s.hint_levels as i32,
            init_friendship: s.initial_friendship as i32,
            init_stats_sum,
            energy_cost_red: s.energy_cost_red as i32,
            wit_friend_recovery: s.wit_friend_recovery as i32,
            event_recovery: s.event_recovery as i32,
            speed_bonus: s.speed_bonus as i32,
            stamina_bonus: s.stamina_bonus as i32,
            power_bonus: s.power_bonus as i32,
            guts_bonus: s.guts_bonus as i32,
            wit_bonus: s.wit_bonus as i32,
            stat_bonus_text: if stat_bonuses.is_empty() { "—".to_string() } else { stat_bonuses.join(", ") },
            scenario_bonus_note: scen_note,
            reason,
            ..Default::default()
        };

        let sim = SimCard::from_computed(msc, s, lb);

        PreparedSupportCard {
            entry,
            sim,
            intrinsic_power,
            compat_skills,
            recovery_power: rec_power,
            is_scen_link,
        }
    }

    fn populate_deck_card_skills(&self, e: &mut DeckCardEntry, msc: &MasterSupportCard, cat_index: usize, style_id: i32) {
        populate_deck_card_skills_with_master(self.master, e, msc, cat_index, style_id);
    }
}

pub fn compute_card_intrinsic_score(
    s: &ComputedSupportStats,
    sid: i32,
    is_scen_link: bool,
    lb: i32,
    skill_val: f64,
) -> f64 {
    let stat_bonus_sum = s.speed_bonus + s.stamina_bonus + s.power_bonus + s.guts_bonus + s.wit_bonus;
    s.friendship_bonus * 0.85
        + s.training_eff * 1.65
        + s.mood_effect * 0.35
        + s.specialty_priority * 0.42
        + s.initial_friendship * 0.32
        + s.race_bonus * (if sid == 4 { 2.8 } else { 0.85 })
        + s.skill_point_bonus * 16.0
        + s.hint_levels * 4.5
        + s.hint_freq * 0.16
        + stat_bonus_sum * 9.5
        + (s.init_speed + s.init_stamina + s.init_power + s.init_guts + s.init_wit) * 0.18
        + s.energy_cost_red * 1.2
        + s.wit_friend_recovery * 3.0
        + if is_scen_link { 32.0 + (lb as f64) * 3.0 } else { 0.0 }
        + skill_val.min(45.0)
}

#[allow(clippy::too_many_arguments)]
pub fn build_populated_deck_card_entry(
    master: &MasterData,
    msc: &MasterSupportCard,
    lb: i32,
    level: i32,
    is_borrow: bool,
    cat_index: usize,
    style_id: i32,
    scen: Option<&MasterScenario>,
    account: &AccountData,
) -> (DeckCardEntry, SimCard) {
    let s = compute_support_effects(msc, level);
    let opt = SupportDeckOptimizer::new(master);
    let mut prep = opt.prepare_card(msc, &s, lb, level, is_borrow, cat_index, style_id, scen);
    populate_deck_card_skills_with_master(master, &mut prep.entry, msc, cat_index, style_id);
    if is_borrow {
        attach_borrow_friends(&mut prep.entry, account);
    }
    (prep.entry, prep.sim)
}

fn populate_deck_card_skills_with_master(
    master: &MasterData,
    e: &mut DeckCardEntry,
    msc: &MasterSupportCard,
    cat_index: usize,
    style_id: i32,
) {
    let mut good_skills = Vec::new();
    let mut good_skill_tiers: Vec<RecommendedSkillItem> = Vec::new();
    let mut seen = HashSet::new();

    for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
        if !seen.insert(sk_id) {
            continue;
        }
        let ev = evaluate_skill_default(master, sk_id, cat_index, style_id);
        if !ev.is_compatible {
            continue;
        }
        let is_evt = msc.event_skill_ids.contains(&sk_id);
        let sk_obj = master.skills.get(&sk_id);
        let sn = sk_obj.map(|s| s.name.clone()).unwrap_or_else(|| master.get_skill_name(sk_id));
        if !good_skills.contains(&sn) {
            good_skills.push(sn.clone());
        }
        let rarity = sk_obj.map(|s| s.rarity).unwrap_or(1);
        let color_tier = if rarity >= 6 {
            "pink"
        } else if rarity == 2 {
            "gold"
        } else {
            "white"
        }
        .to_string();
        let mut item = RecommendedSkillItem {
            skill_id: sk_id,
            name: sn,
            description: sk_obj.map(|s| s.description.clone()).unwrap_or_default(),
            rarity,
            color_tier,
            source: if is_evt { i18n::t("deck.source_event") } else { i18n::t("deck.source_hint") },
            reliability_pct: (ev.reliability * 100.0).round() as i32,
            expected_tt_score: ev.expected_tt_score.round() as i32,
            ..Default::default()
        };
        populate_skill_item(&mut item, sk_obj, Some(&ev));
        good_skill_tiers.push(item);
    }

    good_skill_tiers.sort_by(|a, b| {
        let ta = if a.color_tier == "gold" { 0 } else { 1 };
        let tb = if b.color_tier == "gold" { 0 } else { 1 };
        ta.cmp(&tb).then_with(|| b.tt_per_100_sp.cmp(&a.tt_per_100_sp))
    });
    good_skill_tiers.truncate(5);
    good_skills.truncate(5);
    e.key_skills = good_skills;
    e.key_skill_tiers = good_skill_tiers;
}

fn build_equal_footing_owned_shortlist<'a>(
    owned: &'a [PreparedSupportCard],
    trainee_chara: i32,
    cat_index: usize,
) -> Vec<&'a PreparedSupportCard> {
    let mut by_type: [Vec<&'a PreparedSupportCard>; 6] = Default::default();
    for c in owned {
        if c.entry.chara_id > 0 && c.entry.chara_id == trainee_chara {
            continue;
        }
        by_type[c.sim.type_idx.min(5)].push(c);
    }
    for bucket in &mut by_type {
        bucket.sort_by(|a, b| b.intrinsic_power.total_cmp(&a.intrinsic_power));
    }

    let limits = [
        4,                                     // Speed
        if cat_index >= 2 { 3 } else { 1 },    // Stamina
        3,                                     // Power
        4,                                     // Guts
        4,                                     // Wit
        2,                                     // Pal/Group
    ];

    let mut shortlist = Vec::new();
    let mut seen_ids = HashSet::new();
    for t in 0..6 {
        for c in by_type[t].iter().take(limits[t]) {
            if seen_ids.insert(c.entry.support_card_id) {
                shortlist.push(*c);
            }
        }
    }
    shortlist
}

fn build_equal_footing_borrow_shortlist(
    borrow: &[PreparedSupportCard],
    trainee_chara: i32,
    per_type_limit: usize,
) -> Vec<usize> {
    let mut by_type: [Vec<(usize, f64)>; 6] = Default::default();
    for (idx, c) in borrow.iter().enumerate() {
        if c.entry.chara_id > 0 && c.entry.chara_id == trainee_chara {
            continue;
        }
        let f_bonus = if c.entry.borrow_in_friends { 8.0 } else { 0.0 };
        by_type[c.sim.type_idx.min(5)].push((idx, c.intrinsic_power + f_bonus));
    }
    for bucket in &mut by_type {
        bucket.sort_by(|a, b| b.1.total_cmp(&a.1));
    }

    let mut indices = Vec::new();
    for bucket in &by_type {
        for &(idx, _) in bucket.iter().take(per_type_limit) {
            indices.push(idx);
        }
    }
    indices
}

fn generate_diverse_seeds(
    owned: &[&PreparedSupportCard],
    borrow: Option<&PreparedSupportCard>,
    cat_index: usize,
) -> Vec<Vec<usize>> {
    let borrow_chara = borrow.map(|b| b.entry.chara_id).unwrap_or(0);
    let borrow_type = borrow.map(|b| b.sim.type_idx).unwrap_or(99);

    let pick_seed = |prefs: &[usize]| -> Vec<usize> {
        let mut seed = Vec::with_capacity(5);
        let mut used_charas = HashSet::new();
        if borrow_chara > 0 {
            used_charas.insert(borrow_chara);
        }
        // Prefer scenario link if not already borrowed
        if borrow_type != 5 {
            if let Some((idx, p)) = owned.iter().enumerate().find(|(_, c)| {
                c.is_scen_link && c.sim.type_idx == 5 && (c.entry.chara_id == 0 || !used_charas.contains(&c.entry.chara_id))
            }) {
                seed.push(idx);
                if p.entry.chara_id > 0 {
                    used_charas.insert(p.entry.chara_id);
                }
            }
        }
        // On Med/Long ensure Stamina card in seed if not borrowed
        if cat_index >= 2 && borrow_type != 1 {
            let need_sta = if cat_index == 3 { 2 } else { 1 };
            let mut got = 0;
            for (idx, p) in owned.iter().enumerate() {
                if got >= need_sta || seed.len() >= 5 {
                    break;
                }
                if p.sim.type_idx == 1 && !seed.contains(&idx) && (p.entry.chara_id == 0 || !used_charas.contains(&p.entry.chara_id)) {
                    seed.push(idx);
                    if p.entry.chara_id > 0 {
                        used_charas.insert(p.entry.chara_id);
                    }
                    got += 1;
                }
            }
        }
        for &target_t in prefs {
            if seed.len() >= 5 {
                break;
            }
            for (idx, p) in owned.iter().enumerate() {
                if p.sim.type_idx == target_t
                    && !seed.contains(&idx)
                    && (p.entry.chara_id == 0 || !used_charas.contains(&p.entry.chara_id))
                {
                    seed.push(idx);
                    if p.entry.chara_id > 0 {
                        used_charas.insert(p.entry.chara_id);
                    }
                    break;
                }
            }
        }
        for (idx, p) in owned.iter().enumerate() {
            if seed.len() >= 5 {
                break;
            }
            if !seed.contains(&idx) && (p.entry.chara_id == 0 || !used_charas.contains(&p.entry.chara_id)) {
                seed.push(idx);
                if p.entry.chara_id > 0 {
                    used_charas.insert(p.entry.chara_id);
                }
            }
        }
        seed
    };

    let seed_templates: [&[usize]; 4] = [
        &[0, 0, 4, 4, 0], // Speed + Wit core
        &[3, 3, 3, 0, 4], // Guts core (2-3 Guts + Speed + Wit!)
        &[0, 2, 4, 3, 0], // Speed + Power + Wit/Guts hybrid
        &[0, 4, 3, 2, 1], // Balanced mixed core
    ];

    let mut seeds = Vec::new();
    let mut seen_sets: Vec<Vec<usize>> = Vec::new();
    for tpl in &seed_templates {
        let mut s = pick_seed(tpl);
        let mut sorted = s.clone();
        sorted.sort_unstable();
        if s.len() == 5 && !seen_sets.contains(&sorted) {
            seen_sets.push(sorted);
            seeds.push(std::mem::take(&mut s));
        }
    }
    seeds
}

fn collect_trainee_compat_skills(
    master: &MasterData,
    trainee: Option<&MasterCard>,
    cat_index: usize,
    style_id: i32,
) -> Vec<SkillEvaluation> {
    let mut out = Vec::new();
    let Some(mc) = trainee else { return out };
    if mc.unique_skill_id > 0 {
        let ev = evaluate_skill_default(master, mc.unique_skill_id, cat_index, style_id);
        out.push(ev);
    }
    for ev_sk in &mc.evolved_skills {
        let ev = evaluate_skill_default(master, ev_sk.skill_id, cat_index, style_id);
        if ev.is_compatible {
            out.push(ev);
        }
    }
    for aw in &mc.awakening_skills {
        let ev = evaluate_skill_default(master, aw.skill_id, cat_index, style_id);
        if ev.is_compatible {
            out.push(ev);
        }
    }
    out
}

fn default_sparks_for_cat(cat_index: usize) -> [f64; 5] {
    if cat_index >= 2 {
        [36.0, 96.0, 36.0, 0.0, 0.0]
    } else {
        [48.0, 24.0, 96.0, 0.0, 0.0]
    }
}

fn attach_borrow_friends(entry: &mut DeckCardEntry, account: &AccountData) {
    let mut matches: Vec<&FollowingFriend> = account
        .following_friends
        .iter()
        .filter(|ff| ff.support_card_id == entry.support_card_id && ff.support_limit_break >= 3)
        .collect();
    if matches.is_empty() {
        return;
    }
    matches.sort_by(|a, b| {
        b.support_limit_break
            .cmp(&a.support_limit_break)
            .then_with(|| b.last_login_time.cmp(&a.last_login_time))
    });
    entry.borrow_in_friends = matches[0].support_limit_break >= 4;
    for ff in matches.into_iter().take(4) {
        entry.borrow_friends.push(format!("{} (ID: {}, LB{})", ff.name, ff.viewer_id, ff.support_limit_break));
    }
}
