use crate::i18n;
use crate::master_db::compute_support_effects;
use crate::models::*;
use crate::score_engine::{
    compute_base_tt_from_aggregates, compute_course_pool_stamina_survival,
    estimate_pool_required_stamina, estimate_runner_rank_score_fast, precompute_skill_rank_grade,
};
use crate::skill_desc::populate_skill_item;
use crate::skill_eval::{
    canonical_skill_group_id, evaluate_skill_default, expected_skill_sp_cost,
    skill_hint_hit_prob, SkillEvaluation,
};
use crate::training_sim::{simulate_career_mc, SimCard};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default)]
pub struct CompactSkill {
    pub skill_id: i32,
    pub canon_group_id: i32,
    pub is_native_unique: bool,
    pub is_concentration: bool,
    pub is_recovery: bool,
    pub base_trigger_pts: f64,
    pub effective_proc_prob: f64,
    pub race_perf_bonus: f64,
    pub recovery_hp_pct: f64,
    pub rank_grade_value: i32,
    pub eff_sp_cost: i32,
}

#[derive(Clone)]
pub struct PreparedSupportCard {
    pub entry: DeckCardEntry,
    pub sim: SimCard,
    pub intrinsic_power: f64,
    pub compact_skills: Vec<CompactSkill>,
    pub recovery_power: f64,
    pub recovery_hp_pct: f64,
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
    marginal_rank_weight: f64,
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
            marginal_rank_weight: 0.12,
        }
    }

    pub fn set_marginal_rank_weight(&mut self, weight: f64) {
        self.marginal_rank_weight = weight.clamp(0.015, 0.35);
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
        let mut eval_memo: HashMap<u64, f64> = HashMap::with_capacity(512);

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
                    usize::MAX,
                    trainee,
                    trainee_rarity,
                    None,
                    cat_index,
                    style_id,
                    resolved_scen,
                    &trainee_skill_evals,
                    thorough,
                    3,
                    &mut eval_memo,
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
                        b_idx,
                        trainee,
                        trainee_rarity,
                        None,
                        cat_index,
                        style_id,
                        resolved_scen,
                        &trainee_skill_evals,
                        false,
                        3,
                        &mut eval_memo,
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
                            b_idx,
                            trainee,
                            trainee_rarity,
                            None,
                            cat_index,
                            style_id,
                            resolved_scen,
                            &trainee_skill_evals,
                            3,
                            0,
                            &mut eval_memo,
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

        // Joint 4-profile blue-spark polish on the winning deck
        let profiles = candidate_blue_spark_profiles(cat_index);
        let mut best_spark_label = profiles[0].0.to_string();
        let mut best_spark_arr = profiles[0].1;
        if !global_best_owned.is_empty() {
            let b_ref = global_best_borrow.map(|bi| &base_pool_ref.borrow[bi]);
            let mut best_sp_obj = f64::NEG_INFINITY;
            for &(lbl, arr) in &profiles {
                let obj = self.evaluate_deck_objective(
                    &global_best_owned,
                    &owned_shortlist,
                    b_ref,
                    trainee,
                    trainee_rarity,
                    Some(arr),
                    cat_index,
                    style_id,
                    resolved_scen,
                    &trainee_skill_evals,
                    24,
                );
                if obj > best_sp_obj {
                    best_sp_obj = obj;
                    best_spark_label = lbl.to_string();
                    best_spark_arr = arr;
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
        plan.recommended_blue_sparks = best_spark_label;
        plan.recommended_blue_array = best_spark_arr;
        plan
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_memoized(
        &self,
        cur: &[usize],
        owned: &[&PreparedSupportCard],
        borrow: Option<&PreparedSupportCard>,
        borrow_key: usize,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks_opt: Option<[f64; 5]>,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[CompactSkill],
        rollouts: usize,
        memo: &mut HashMap<u64, f64>,
    ) -> f64 {
        let key = deck_memo_key(cur, borrow_key);
        if let Some(&v) = memo.get(&key) {
            return v;
        }
        let v = self.evaluate_deck_objective(cur, owned, borrow, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts);
        memo.insert(key, v);
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn optimize_deck_from_seed(
        &self,
        mut cur: Vec<usize>,
        owned: &[&PreparedSupportCard],
        borrow: Option<&PreparedSupportCard>,
        borrow_key: usize,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks_opt: Option<[f64; 5]>,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[CompactSkill],
        do_2swap: bool,
        rollouts: usize,
        memo: &mut HashMap<u64, f64>,
    ) -> (Vec<usize>, f64) {
        let mut cur_obj = self.eval_memoized(&cur, owned, borrow, borrow_key, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts, memo);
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
                    let obj = self.eval_memoized(&cur, owned, borrow, borrow_key, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts, memo);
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
            (cur, cur_obj) = self.run_2swap(cur, cur_obj, owned, borrow, borrow_key, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts, 0, memo);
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
        borrow_key: usize,
        trainee: Option<&MasterCard>,
        trainee_rarity: i32,
        blue_sparks_opt: Option<[f64; 5]>,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[CompactSkill],
        rollouts: usize,
        depth: usize,
        memo: &mut HashMap<u64, f64>,
    ) -> (Vec<usize>, f64) {
        if depth >= 3 || cur.len() < 5 || owned.len() < 7 {
            return (cur, cur_obj);
        }
        let trainee_chara = trainee.map(|t| t.chara_id).unwrap_or(0);
        let borrow_chara = borrow.map(|b| b.entry.chara_id).unwrap_or(0);

        // Candidate pairs from unused shortlist cards (prioritizing same-type pairs for rainbow synergy)
        let mut unused: Vec<usize> = (0..owned.len()).filter(|i| !cur.contains(i)).collect();
        unused.sort_by(|&a, &b| owned[b].intrinsic_power.total_cmp(&owned[a].intrinsic_power));
        unused.truncate(8);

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
                if owned[ui].sim.type_idx == owned[uj].sim.type_idx {
                    pairs.push((ui, uj));
                }
            }
        }
        for i in 0..unused.len() {
            for j in (i + 1)..unused.len() {
                if pairs.len() >= 16 {
                    break;
                }
                let ui = unused[i];
                let uj = unused[j];
                let ci = owned[ui].entry.chara_id;
                let cj = owned[uj].entry.chara_id;
                if (ci > 0 && ci == cj) || owned[ui].sim.type_idx == owned[uj].sim.type_idx {
                    continue;
                }
                pairs.push((ui, uj));
            }
        }
        pairs.truncate(16);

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
                    let obj = self.eval_memoized(&cur, owned, borrow, borrow_key, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts, memo);
                    if obj > cur_obj + 8.0 {
                        cur_obj = obj;
                        return self.run_2swap(cur, cur_obj, owned, borrow, borrow_key, trainee, trainee_rarity, blue_sparks_opt, cat_index, style_id, scen, trainee_skills, rollouts, depth + 1, memo);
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
        blue_sparks_opt: Option<[f64; 5]>,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        trainee_skills: &[CompactSkill],
        rollouts: usize,
    ) -> f64 {
        let mut sim_cards = [SimCard::default(); 6];
        let mut sim_len = 0_usize;
        let mut rec_power = 0.0;
        let mut rec_hp_pct = 0.0;
        let mut scen_link_bonus = 0.0;
        for &i in owned_idx {
            let p = owned[i];
            if sim_len < 6 {
                sim_cards[sim_len] = p.sim;
                sim_len += 1;
            }
            rec_power += p.recovery_power;
            rec_hp_pct += p.recovery_hp_pct;
            if p.is_scen_link {
                scen_link_bonus += 45.0;
            }
        }
        if let Some(b) = borrow {
            if sim_len < 6 {
                sim_cards[sim_len] = b.sim;
                sim_len += 1;
            }
            rec_power += b.recovery_power;
            rec_hp_pct += b.recovery_hp_pct;
            if b.is_scen_link {
                scen_link_bonus += 45.0;
            }
        }

        let blue_sparks = blue_sparks_opt.unwrap_or_else(|| select_complementary_blue_sparks(&sim_cards[..sim_len], cat_index));

        let pool = &self.master.track_pools[cat_index.min(4)];
        let target_spd = scen.map(|s| s.cap_speed).unwrap_or(1500);
        let target_sta = Some(estimate_pool_required_stamina(
            pool,
            cat_index,
            style_id,
            target_spd,
            620,
            rec_hp_pct.clamp(0.0, 0.25),
        ));
        let sim_res = simulate_career_mc(
            &sim_cards[..sim_len],
            trainee,
            trainee_rarity,
            blue_sparks,
            cat_index,
            scen,
            rec_power,
            target_sta,
            135,
            rollouts,
        );

        let est_dist_s_prob = 0.35;
        let (_, unrecovered_deficit) = compute_course_pool_stamina_survival(
            pool,
            cat_index,
            style_id,
            7,
            est_dist_s_prob,
            sim_res.stats[0],
            sim_res.stats[1],
            sim_res.stats[3],
            sim_res.stats[4],
            0.0,
        );

        // Zero-allocation skill gather, dedup, and stack 0-1 MCKP DP
        let mut buf = [CompactSkill::default(); 96];
        let mut n_raw = 0_usize;
        for &cs in trainee_skills {
            if n_raw < 96 {
                buf[n_raw] = cs;
                n_raw += 1;
            }
        }
        for &i in owned_idx {
            for &cs in &owned[i].compact_skills {
                if n_raw < 96 {
                    buf[n_raw] = cs;
                    n_raw += 1;
                }
            }
        }
        if let Some(b) = borrow {
            for &cs in &b.compact_skills {
                if n_raw < 96 {
                    buf[n_raw] = cs;
                    n_raw += 1;
                }
            }
        }

        buf[..n_raw].sort_unstable_by(|a, b| {
            a.canon_group_id
                .cmp(&b.canon_group_id)
                .then_with(|| a.skill_id.cmp(&b.skill_id))
                .then_with(|| a.eff_sp_cost.cmp(&b.eff_sp_cost))
        });

        // In-place dedup by skill_id with multi-card hint overlap discount
        let mut n = 0_usize;
        for i in 0..n_raw {
            if n > 0 && buf[i].skill_id == buf[n - 1].skill_id {
                if !buf[n - 1].is_native_unique {
                    buf[n - 1].eff_sp_cost = ((buf[n - 1].eff_sp_cost as f64) * 0.92).round().max(50.0) as i32;
                }
            } else {
                buf[n] = buf[i];
                n += 1;
            }
        }

        let mut skill_pts = 0.0_f64;
        let mut race_perf = 0.0_f64;
        let mut recovery_hp_pct = 0.0_f64;
        let mut has_conc = false;
        let mut skill_grade_sum = 0_i32;

        let mut occ_groups = [0_i32; 8];
        let mut occ_len = 0_usize;
        for i in 0..n {
            let s = buf[i];
            if s.is_native_unique {
                skill_pts += s.base_trigger_pts * s.effective_proc_prob;
                race_perf += s.race_perf_bonus * s.effective_proc_prob;
                if s.is_concentration {
                    has_conc = true;
                }
                if s.is_recovery {
                    let hp = if s.recovery_hp_pct > 0.0 { s.recovery_hp_pct } else { 0.035 };
                    recovery_hp_pct += hp * s.effective_proc_prob;
                }
                if occ_len < 8 {
                    occ_groups[occ_len] = s.canon_group_id;
                    occ_len += 1;
                }
            }
        }

        const STEP: i32 = 25;
        const MAX_CAP: usize = 120;
        const MAX_GROUPS: usize = 48;
        let usable_sp = ((sim_res.sp_budget as f64) * 0.80).round() as i32;
        let cap = (usable_sp.max(0) / STEP).clamp(0, MAX_CAP as i32) as usize;

        if cap > 0 && n > 0 {
            let mut dp = [0.0_f64; MAX_CAP + 1];
            let mut choices = [[-1_i8; MAX_CAP + 1]; MAX_GROUPS];
            let mut grp_cws = [[0_usize; 8]; MAX_GROUPS];
            let mut n_groups = 0_usize;

            let mut idx = 0_usize;
            while idx < n && n_groups < MAX_GROUPS {
                let gid = buf[idx].canon_group_id;
                let start = idx;
                while idx < n && buf[idx].canon_group_id == gid {
                    idx += 1;
                }
                let end = idx;
                if occ_groups[..occ_len].contains(&gid) {
                    continue;
                }

                // Collect valid options for this group (up to 8)
                let mut opts: [(usize, f64, usize); 8] = [(0, 0.0, 0); 8];
                let mut k_cnt = 0_usize;
                for pos in start..end {
                    let s = buf[pos];
                    if s.is_native_unique || s.eff_sp_cost <= 0 || s.eff_sp_cost > usable_sp {
                        continue;
                    }
                    let cw = ((s.eff_sp_cost + STEP - 1) / STEP) as usize;
                    if cw == 0 || cw > cap {
                        continue;
                    }
                    let rec_bonus = if s.is_recovery && unrecovered_deficit > 0.01 {
                        let cov = ((s.recovery_hp_pct * s.effective_proc_prob) / unrecovered_deficit).min(1.0);
                        cov * unrecovered_deficit * 3200.0
                    } else {
                        0.0
                    };
                    let val = s.base_trigger_pts * s.effective_proc_prob
                        + s.race_perf_bonus * s.effective_proc_prob * 0.28
                        + rec_bonus;
                    if val > 0.0 && k_cnt < 8 {
                        opts[k_cnt] = (pos, val, cw);
                        k_cnt += 1;
                    }
                }
                if k_cnt == 0 {
                    continue;
                }

                let g = n_groups;
                if k_cnt == 1 {
                    let (pos, val, cw) = opts[0];
                    grp_cws[g][0] = pos;
                    for w in (cw..=cap).rev() {
                        let cand_v = dp[w - cw] + val;
                        if cand_v > dp[w] + 1e-9 {
                            dp[w] = cand_v;
                            choices[g][w] = 0;
                        }
                    }
                } else {
                    let prev_dp = dp;
                    for k in 0..k_cnt {
                        let (pos, val, cw) = opts[k];
                        grp_cws[g][k] = pos;
                        for w in cw..=cap {
                            let cand_v = prev_dp[w - cw] + val;
                            if cand_v > dp[w] + 1e-9 {
                                dp[w] = cand_v;
                                choices[g][w] = k as i8;
                            }
                        }
                    }
                }
                n_groups += 1;
            }

            let mut w = cap;
            for g in (0..n_groups).rev() {
                let k = choices[g][w];
                if k >= 0 {
                    let s = buf[grp_cws[g][k as usize]];
                    let cw = ((s.eff_sp_cost + STEP - 1) / STEP) as usize;
                    w = w.saturating_sub(cw);
                    skill_pts += s.base_trigger_pts * s.effective_proc_prob;
                    race_perf += s.race_perf_bonus * s.effective_proc_prob;
                    if s.is_concentration {
                        has_conc = true;
                    }
                    if s.is_recovery {
                        let hp = if s.recovery_hp_pct > 0.0 { s.recovery_hp_pct } else { 0.015 };
                        recovery_hp_pct += hp * s.effective_proc_prob;
                    }
                    skill_grade_sum += s.rank_grade_value;
                }
            }
        }

        let (surf_apt, dist_apt, st_apt) = if let Some(mc) = trainee {
            (
                mc.get_surface_aptitude(cat_index).max(7),
                mc.get_distance_aptitude(cat_index).max(7),
                mc.get_style_aptitude(style_id).max(7),
            )
        } else {
            (7, 7, 7)
        };

        let (base_total, _, _, _, _) = compute_base_tt_from_aggregates(
            pool,
            cat_index,
            style_id,
            surf_apt,
            dist_apt,
            est_dist_s_prob,
            st_apt,
            sim_res.stats[0],
            sim_res.stats[1],
            sim_res.stats[2],
            sim_res.stats[3],
            sim_res.stats[4],
            skill_pts,
            recovery_hp_pct,
            race_perf,
            has_conc,
            false,
        );

        let rank_score = estimate_runner_rank_score_fast(
            sim_res.stats,
            skill_grade_sum,
            trainee_rarity,
            if trainee_rarity >= 3 { 6 } else { 5 },
        );

        let friend_nudge = if borrow.is_some_and(|b| b.entry.borrow_in_friends) { 60.0 } else { 0.0 };
        base_total + (rank_score as f64) * self.marginal_rank_weight + scen_link_bonus + friend_nudge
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
        let mut compact_skills: Vec<CompactSkill> = Vec::new();
        let mut seen = HashSet::new();
        let mut skill_val = 0.0;
        let mut rec_power = 0.0;
        let mut rec_hp_pct = 0.0;
        let single_meta = [(sc_id, s.hint_levels, s.hint_freq)];
        for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
            if !seen.insert(sk_id) {
                continue;
            }
            let ev = evaluate_skill_default(self.master, sk_id, cat_index, style_id);
            if !ev.is_compatible || ev.is_sp_trap {
                continue;
            }
            let is_evt = msc.event_skill_ids.contains(&sk_id);
            let hit_w = if is_evt {
                1.0
            } else {
                skill_hint_hit_prob(msc.hint_skill_ids.len(), s.hint_freq)
            };
            let w = if is_evt {
                if ev.is_gold_or_evolved { 0.018 } else { 0.008 }
            } else {
                0.010 * hit_w
            };
            skill_val += ev.expected_tt_score * w * (ev.tt_per_100_sp / 300.0).clamp(0.75, 1.35);
            if ev.is_recovery {
                let hp = if ev.recovery_hp_pct > 0.0 {
                    ev.recovery_hp_pct
                } else if ev.is_gold_or_evolved {
                    0.055
                } else {
                    0.015
                };
                rec_hp_pct += hp * ev.effective_proc_prob * hit_w;
                rec_power += if ev.is_gold_or_evolved { 140.0 * hit_w } else { 55.0 * hit_w };
            }
            let eff_sp_cost = expected_skill_sp_cost(self.master, &ev, is_evt, false, false, &single_meta);
            let canon_group_id = canonical_skill_group_id(self.master, sk_id);
            let rank_grade_value = precompute_skill_rank_grade(self.master, sk_id, ev.is_gold_or_evolved);
            compact_skills.push(CompactSkill {
                skill_id: sk_id,
                canon_group_id,
                is_native_unique: ev.is_native_unique,
                is_concentration: ev.is_concentration,
                is_recovery: ev.is_recovery,
                base_trigger_pts: ev.base_trigger_pts,
                effective_proc_prob: ev.effective_proc_prob,
                race_perf_bonus: ev.race_perf_bonus,
                recovery_hp_pct: ev.recovery_hp_pct,
                rank_grade_value,
                eff_sp_cost,
            });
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
            hint_freq: s.hint_freq as i32,
            failure_protection: s.failure_protection as i32,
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
            compact_skills,
            recovery_power: rec_power,
            recovery_hp_pct: rec_hp_pct,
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

fn deck_memo_key(cur: &[usize], borrow_key: usize) -> u64 {
    let mut s = [0_u16; 5];
    let n = cur.len().min(5);
    for i in 0..n {
        s[i] = cur[i].min(1023) as u16;
    }
    s[..n].sort_unstable();
    let mut h = ((borrow_key as u64) & 0xFFF) << 50;
    for i in 0..n {
        h |= (s[i] as u64) << (i * 10);
    }
    h
}

fn make_compact_trainee_skill(master: &MasterData, ev: SkillEvaluation) -> CompactSkill {
    let eff_sp_cost = expected_skill_sp_cost(master, &ev, false, true, false, &[]);
    let canon_group_id = canonical_skill_group_id(master, ev.skill_id);
    let rank_grade_value = if ev.is_native_unique {
        0
    } else {
        precompute_skill_rank_grade(master, ev.skill_id, ev.is_gold_or_evolved)
    };
    CompactSkill {
        skill_id: ev.skill_id,
        canon_group_id,
        is_native_unique: ev.is_native_unique,
        is_concentration: ev.is_concentration,
        is_recovery: ev.is_recovery,
        base_trigger_pts: ev.base_trigger_pts,
        effective_proc_prob: ev.effective_proc_prob,
        race_perf_bonus: ev.race_perf_bonus,
        recovery_hp_pct: ev.recovery_hp_pct,
        rank_grade_value,
        eff_sp_cost,
    }
}

fn collect_trainee_compat_skills(
    master: &MasterData,
    trainee: Option<&MasterCard>,
    cat_index: usize,
    style_id: i32,
) -> Vec<CompactSkill> {
    let mut out = Vec::new();
    let Some(mc) = trainee else { return out };
    if mc.unique_skill_id > 0 {
        let ev = evaluate_skill_default(master, mc.unique_skill_id, cat_index, style_id);
        out.push(make_compact_trainee_skill(master, ev));
    }
    for ev_sk in &mc.evolved_skills {
        let ev = evaluate_skill_default(master, ev_sk.skill_id, cat_index, style_id);
        if ev.is_compatible {
            out.push(make_compact_trainee_skill(master, ev));
        }
    }
    for aw in &mc.awakening_skills {
        let ev = evaluate_skill_default(master, aw.skill_id, cat_index, style_id);
        if ev.is_compatible {
            out.push(make_compact_trainee_skill(master, ev));
        }
    }
    out
}

pub fn candidate_blue_spark_profiles(cat_index: usize) -> [(&'static str, [f64; 5]); 4] {
    if cat_index == 2 || cat_index == 3 {
        [
            ("10★ Stamina / 4★ Power", [0.0, 120.0, 48.0, 0.0, 0.0]),
            ("10★ Stamina / 4★ Speed", [48.0, 120.0, 0.0, 0.0, 0.0]),
            ("8★ Power / 6★ Stamina", [0.0, 72.0, 96.0, 0.0, 0.0]),
            ("8★ Stamina / 6★ Wit", [0.0, 96.0, 0.0, 0.0, 72.0]),
        ]
    } else {
        [
            ("9★ Power / 5★ Speed", [60.0, 0.0, 108.0, 0.0, 0.0]),
            ("8★ Stamina / 6★ Power", [0.0, 96.0, 72.0, 0.0, 0.0]),
            ("8★ Speed / 6★ Stamina", [96.0, 72.0, 0.0, 0.0, 0.0]),
            ("8★ Power / 6★ Wit", [0.0, 0.0, 96.0, 0.0, 72.0]),
        ]
    }
}

pub fn select_complementary_blue_sparks(cards: &[SimCard], cat_index: usize) -> [f64; 5] {
    let mut cnt = [0_i32; 6];
    for c in cards {
        cnt[c.type_idx.min(5)] += 1;
    }
    let profiles = candidate_blue_spark_profiles(cat_index);
    if cat_index == 2 || cat_index == 3 {
        if cnt[1] >= 2 {
            profiles[2].1 // 8* Pow / 6* Sta
        } else if cnt[4] == 0 && (cnt[3] >= 1 || cnt[1] >= 1) {
            profiles[3].1 // 8* Sta / 6* Wit
        } else if cnt[0] <= 1 {
            profiles[1].1 // 10* Sta / 4* Spd
        } else {
            profiles[0].1 // 10* Sta / 4* Pow
        }
    } else if cnt[3] >= 2 {
        profiles[1].1 // 8* Sta / 6* Pow complements Guts decks
    } else if cnt[0] <= 1 {
        profiles[2].1 // 8* Spd / 6* Sta
    } else if cnt[4] == 0 {
        profiles[3].1 // 8* Pow / 6* Wit
    } else {
        profiles[0].1 // 9* Pow / 5* Spd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joint_blue_sparks_adapt_to_guts_vs_speed_decks() {
        let mk = |type_idx: usize| SimCard {
            type_idx,
            ..Default::default()
        };
        let guts_deck = [mk(0), mk(3), mk(3), mk(3), mk(4), mk(5)];
        let spd_deck = [mk(0), mk(0), mk(0), mk(4), mk(4), mk(5)];

        let sp_guts = select_complementary_blue_sparks(&guts_deck, 1);
        let sp_spd = select_complementary_blue_sparks(&spd_deck, 1);
        assert!(sp_guts[1] > sp_spd[1], "Guts deck should pick Stamina sparks: {:?} vs {:?}", sp_guts, sp_spd);
        assert!(sp_spd[2] >= 96.0, "Speed deck should prioritize Power sparks: {:?}", sp_spd);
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
