use crate::i18n;
use crate::master_db::compute_support_effects;
use crate::models::*;
use crate::skill_desc::populate_skill_item;
use crate::skill_eval::evaluate_skill_default;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default)]
pub struct BaseDeckPool {
    pub owned: Vec<DeckCardEntry>,
    pub borrow: Vec<DeckCardEntry>,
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

    pub fn build_best_deck(
        &self,
        trainee: Option<&MasterCard>,
        account: &AccountData,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
        pool_cache: Option<&mut HashMap<i64, BaseDeckPool>>,
        populate_skills: bool,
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

        let mut owned_scored: Vec<DeckCardEntry> = base_pool_ref
            .owned
            .iter()
            .filter(|b| b.chara_id != trainee_chara)
            .map(|b| clone_with_delta(b, compute_trainee_delta(&b.type_name, trainee, cat_index)))
            .collect();
        owned_scored.sort_by(|a, b| b.score.total_cmp(&a.score));

        let mut borrow_scored: Vec<DeckCardEntry> = base_pool_ref
            .borrow
            .iter()
            .filter(|b| b.chara_id != trainee_chara)
            .map(|b| clone_with_delta(b, compute_trainee_delta(&b.type_name, trainee, cat_index)))
            .collect();
        borrow_scored.sort_by(|a, b| b.score.total_cmp(&a.score));

        let quotas = get_quotas(cat_index);

        let mut best_total = -1.0;
        let mut best_six: Option<Vec<DeckCardEntry>> = None;
        let mut best_borrow: Option<DeckCardEntry> = None;

        let borrow_cands = borrow_scored.len().min(10);
        if borrow_cands == 0 {
            best_six = Some(select_cards_respecting_quotas(&owned_scored, &quotas, None, 6));
        } else {
            for cand_borrow in borrow_scored.iter().take(borrow_cands) {
                let mut rem = quotas.clone();
                let bt = normalize_bucket(&cand_borrow.type_name, cat_index);
                if let Some(q) = rem.get_mut(bt) {
                    if *q > 0 {
                        *q -= 1;
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
                let picked_owned = select_cards_respecting_quotas(&owned_scored, &rem, Some(cand_borrow), 5);
                let mut sum = cand_borrow.score + picked_owned.iter().map(|c| c.score).sum::<f64>();
                sum += evaluate_deck_synergy(&picked_owned, Some(cand_borrow), cat_index, resolved_scen);
                if sum > best_total {
                    best_total = sum;
                    best_borrow = Some(cand_borrow.clone());
                    let mut combined = picked_owned;
                    combined.push(cand_borrow.clone());
                    best_six = Some(combined);
                }
            }
        }

        let mut best_six = best_six.unwrap_or_else(|| select_cards_respecting_quotas(&owned_scored, &quotas, None, 6));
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
            let key = c.type_name.as_str();
            let val = counts.get(key).copied().unwrap_or(0) + 1;
            counts.insert(
                match key {
                    "Speed" => "Speed",
                    "Stamina" => "Stamina",
                    "Power" => "Power",
                    "Wit" => "Wit",
                    "Pal" => "Pal",
                    "Group" => "Group",
                    "Guts" => "Guts",
                    _ => "Other",
                },
                val,
            );
        }

        let pat: Vec<String> = ["Speed", "Stamina", "Power", "Wit", "Pal", "Group", "Guts"]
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
        plan.borrow_card = best_borrow;
        plan.total_race_bonus = total_rb;
        plan.owned_count = owned_cnt;
        plan.deck_score = (total_score * 10.0).round() / 10.0;
        plan.deck_pattern = pat.join(" / ");
        plan.scenario_bonus_summary = bonus_notes.join(" · ");
        plan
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
            let entry = self.score_card(&osc.master, &osc.stats, osc.limit_break, eval_lv, false, cat_index, style_id, scen);
            pool.owned.push(entry);
        }
        for &msc in &self.borrow_pool {
            if let Some(owned) = account.owned_support_by_id.get(&msc.support_card_id) {
                if owned.limit_break >= 4 {
                    continue;
                }
            }
            let mlb_stats = self.borrow_mlb_stats.get(&msc.support_card_id).unwrap();
            let mut entry = self.score_card(msc, mlb_stats, 4, 50, true, cat_index, style_id, scen);
            attach_borrow_friends(&mut entry, account);
            if entry.borrow_in_friends {
                entry.score = ((entry.score + 3.5) * 10.0).round() / 10.0;
            }
            pool.borrow.push(entry);
        }
        pool
    }

    #[allow(clippy::too_many_arguments)]
    fn score_card(
        &self,
        msc: &MasterSupportCard,
        s: &ComputedSupportStats,
        lb: i32,
        level: i32,
        is_borrow: bool,
        cat_index: usize,
        style_id: i32,
        scen: Option<&MasterScenario>,
    ) -> DeckCardEntry {
        let sid = scen.map(|x| x.scenario_id).unwrap_or(5);
        let tn = msc.type_name();
        let mut score = 0.0;

        let w_friend = if sid == 5 { 0.82 } else { 0.72 };
        let w_te = if sid == 5 { 1.65 } else { 1.55 };
        let w_spec = if sid == 5 { 0.42 } else { 0.38 };
        let w_rb = if sid == 4 { 2.80 } else { 0.85 };
        let w_sp = if sid == 3 { 20.0 } else { 16.0 };
        let w_hint = if sid == 3 { 5.5 } else { 4.5 };

        score += s.friendship_bonus * w_friend;
        score += s.training_eff * w_te;
        score += s.mood_effect * 0.35;
        score += s.specialty_priority * w_spec;
        score += s.initial_friendship * 0.30;
        score += s.race_bonus * w_rb;
        score += s.skill_point_bonus * w_sp;
        score += s.hint_levels * w_hint + s.hint_freq * 0.16;

        let w_spd = 10.5;
        let w_sta = if cat_index == 3 { 11.5 } else if cat_index == 2 { 7.5 } else { 1.5 };
        let w_pow = if cat_index == 0 || cat_index == 1 || cat_index == 4 { 8.0 } else { 4.5 };
        let w_gut = 2.0;
        let w_wit = 10.5;
        score += s.speed_bonus * w_spd
            + s.stamina_bonus * w_sta
            + s.power_bonus * w_pow
            + s.guts_bonus * w_gut
            + s.wit_bonus * w_wit;

        match tn {
            "Speed" => score += if sid == 3 { 32.0 } else { 28.0 },
            "Wit" => score += if cat_index == 3 { 16.0 } else if sid == 3 { 29.0 } else { 25.0 },
            "Stamina" => score += if cat_index == 3 { 32.0 } else if cat_index == 2 { 20.0 } else { -8.0 },
            "Power" => score += if cat_index == 0 || cat_index == 1 || cat_index == 4 { 18.0 } else { 6.0 },
            "Guts" => score += if sid == 5 { 7.0 } else { 3.0 },
            "Pal" | "Group" => score += 20.0 + (lb as f64) * 4.0,
            _ => {}
        }

        let mut scen_note = String::new();
        let sc_id = msc.support_card_id;
        if sid == 5 {
            if sc_id == 30137 {
                score += 55.0 + (lb as f64) * 5.0;
                scen_note = i18n::t("deck.link_gm");
            } else if matches!(sc_id, 30052 | 10083 | 30036 | 10060 | 30021 | 10021 | 20021 | 10022) {
                score -= 18.0;
            }
        } else if sid == 3 {
            if sc_id == 30052 {
                score += 52.0 + (lb as f64) * 5.0;
                scen_note = i18n::t("deck.link_gc");
            } else if sc_id == 10083 {
                score += 28.0;
                scen_note = i18n::t("deck.link_gc_r");
            } else if matches!(sc_id, 30137 | 30036 | 10060 | 30021 | 10021 | 20021 | 10022) {
                score -= 18.0;
            }
            if let Some(sc) = scen {
                if sc.link_chara_ids.contains(&msc.chara_id) {
                    score += 9.0;
                    if scen_note.is_empty() {
                        scen_note = i18n::t("deck.link_gc_chara");
                    }
                }
            }
        } else if sid == 4 {
            if tn == "Pal" || tn == "Group" {
                score -= 25.0;
            } else if s.race_bonus >= 10.0 {
                scen_note = format!("Race Bonus +{}% (Trackblazer)", s.race_bonus as i32);
            }
        } else if sid == 2 {
            if sc_id == 30036 {
                score += 45.0 + (lb as f64) * 4.0;
                scen_note = i18n::t("deck.link_uc");
            } else if sc_id == 10060 {
                score += 22.0;
                scen_note = i18n::t("deck.link_uc_r");
            } else if matches!(sc_id, 30137 | 30052 | 10083) {
                score -= 16.0;
            }
            if let Some(sc) = scen {
                if sc.link_chara_ids.contains(&msc.chara_id) {
                    score += 6.5;
                    if scen_note.is_empty() {
                        scen_note = i18n::t("deck.link_uc_chara");
                    }
                }
            }
        } else if sc_id == 30021 || sc_id == 20021 {
            score += 35.0 + (lb as f64) * 3.0;
            scen_note = i18n::t("deck.link_ura");
        } else if matches!(sc_id, 30137 | 30052 | 10083 | 30036) {
            score -= 14.0;
        }

        let mut skill_bonus = 0.0;
        let mut seen = HashSet::new();
        for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
            if !seen.insert(sk_id) {
                continue;
            }
            let ev = evaluate_skill_default(self.master, sk_id, cat_index, style_id);
            if !ev.is_compatible {
                continue;
            }
            let mult = if msc.event_skill_ids.contains(&sk_id) { 0.022 } else { 0.008 };
            skill_bonus += ev.expected_tt_score * mult;
        }
        score += skill_bonus.min(42.0) + msc.curated_meta_bonus;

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

        DeckCardEntry {
            support_card_id: msc.support_card_id,
            chara_id: msc.chara_id,
            name: msc.full_name.clone(),
            type_name: tn.to_string(),
            rarity_label: rarity_label(msc.rarity).to_string(),
            limit_break: lb,
            level,
            is_borrow,
            score: (score * 10.0).round() / 10.0,
            friendship_bonus: s.friendship_bonus as i32,
            training_eff: s.training_eff as i32,
            mood_effect: s.mood_effect as i32,
            specialty_priority: s.specialty_priority as i32,
            race_bonus: s.race_bonus as i32,
            skill_point_bonus: s.skill_point_bonus as i32,
            hint_levels: s.hint_levels as i32,
            stat_bonus_text: if stat_bonuses.is_empty() { "—".to_string() } else { stat_bonuses.join(", ") },
            scenario_bonus_note: scen_note,
            reason,
            ..Default::default()
        }
    }

    fn populate_deck_card_skills(&self, e: &mut DeckCardEntry, msc: &MasterSupportCard, cat_index: usize, style_id: i32) {
        let mut good_skills = Vec::new();
        let mut good_skill_tiers: Vec<RecommendedSkillItem> = Vec::new();
        let mut seen = HashSet::new();

        for &sk_id in msc.event_skill_ids.iter().chain(msc.hint_skill_ids.iter()) {
            if !seen.insert(sk_id) {
                continue;
            }
            let ev = evaluate_skill_default(self.master, sk_id, cat_index, style_id);
            if !ev.is_compatible {
                continue;
            }
            let is_evt = msc.event_skill_ids.contains(&sk_id);
            let sk_obj = self.master.skills.get(&sk_id);
            let sn = sk_obj.map(|s| s.name.clone()).unwrap_or_else(|| self.master.get_skill_name(sk_id));
            if !good_skills.contains(&sn) {
                good_skills.push(sn.clone());
            }
            let rarity = sk_obj.map(|s| s.rarity).unwrap_or(if is_evt { 2 } else { 1 });
            let color_tier = if rarity == 2 || is_evt { "gold" } else { "white" }.to_string();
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
            ta.cmp(&tb).then_with(|| b.expected_tt_score.cmp(&a.expected_tt_score))
        });
        good_skill_tiers.truncate(5);
        good_skills.truncate(5);
        e.key_skills = good_skills;
        e.key_skill_tiers = good_skill_tiers;
    }
}

fn compute_trainee_delta(type_name: &str, trainee: Option<&MasterCard>, cat_index: usize) -> f64 {
    let Some(t) = trainee else { return 0.0 };
    let mut d = 0.0;
    if type_name == "Speed" && t.talent_speed == 0 {
        d += 5.0;
    }
    if type_name == "Stamina" && t.talent_stamina == 0 && cat_index >= 2 {
        d += 6.0;
    }
    if type_name == "Wit" && t.talent_wiz >= 10 {
        d += 4.0;
    }
    d
}

fn clone_with_delta(s: &DeckCardEntry, delta: f64) -> DeckCardEntry {
    let mut c = s.clone();
    c.score = ((s.score + delta) * 10.0).round() / 10.0;
    c
}

fn get_quotas(cat_index: usize) -> HashMap<&'static str, i32> {
    let mut q = HashMap::new();
    if cat_index == 3 {
        q.insert("Speed", 2);
        q.insert("Stamina", 2);
        q.insert("Wit", 1);
        q.insert("Flex", 1);
    } else if cat_index == 2 {
        q.insert("Speed", 3);
        q.insert("Stamina", 1);
        q.insert("Wit", 1);
        q.insert("Flex", 1);
    } else {
        q.insert("Speed", 3);
        q.insert("Wit", 2);
        q.insert("Flex", 1);
    }
    q
}

fn normalize_bucket(type_name: &str, cat_index: usize) -> &'static str {
    if type_name == "Speed" {
        "Speed"
    } else if type_name == "Wit" {
        "Wit"
    } else if type_name == "Stamina" && cat_index >= 2 {
        "Stamina"
    } else {
        "Flex"
    }
}

fn select_cards_respecting_quotas(
    sorted_pool: &[DeckCardEntry],
    quotas: &HashMap<&'static str, i32>,
    borrow: Option<&DeckCardEntry>,
    count_needed: usize,
) -> Vec<DeckCardEntry> {
    let mut selected = Vec::new();
    let mut used_charas = HashSet::new();
    let mut used_cards = HashSet::new();
    if let Some(b) = borrow {
        if b.chara_id > 0 {
            used_charas.insert(b.chara_id);
        }
        used_cards.insert(b.support_card_id);
    }

    let mut rem = quotas.clone();
    let cat_hint = match rem.get("Stamina").copied() {
        Some(v) if v >= 2 => 3,
        Some(_) => 2,
        None => 0,
    };

    for c in sorted_pool {
        if selected.len() >= count_needed {
            break;
        }
        if used_cards.contains(&c.support_card_id) || (c.chara_id > 0 && used_charas.contains(&c.chara_id)) {
            continue;
        }
        let b = normalize_bucket(&c.type_name, cat_hint);
        if let Some(q) = rem.get_mut(b) {
            if *q > 0 {
                *q -= 1;
                used_cards.insert(c.support_card_id);
                if c.chara_id > 0 {
                    used_charas.insert(c.chara_id);
                }
                selected.push(c.clone());
            }
        }
    }

    for c in sorted_pool {
        if selected.len() >= count_needed {
            break;
        }
        if used_cards.contains(&c.support_card_id) || (c.chara_id > 0 && used_charas.contains(&c.chara_id)) {
            continue;
        }
        used_cards.insert(c.support_card_id);
        if c.chara_id > 0 {
            used_charas.insert(c.chara_id);
        }
        selected.push(c.clone());
    }
    selected
}

fn evaluate_deck_synergy(
    owned: &[DeckCardEntry],
    borrow: Option<&DeckCardEntry>,
    cat_index: usize,
    scen: Option<&MasterScenario>,
) -> f64 {
    let sid = scen.map(|s| s.scenario_id).unwrap_or(5);
    let mut bonus = 0.0;
    let mut has_pal_or_group = borrow.is_some_and(|b| b.type_name == "Pal" || b.type_name == "Group");
    let mut has_creek = borrow.is_some_and(|b| b.support_card_id == 30016);
    let mut has_30137 = borrow.is_some_and(|b| b.support_card_id == 30137);
    let mut has_30052 = borrow.is_some_and(|b| b.support_card_id == 30052);
    let mut has_10083 = borrow.is_some_and(|b| b.support_card_id == 10083);
    let mut has_30036 = borrow.is_some_and(|b| b.support_card_id == 30036);
    let mut has_ura_pal = borrow.is_some_and(|b| b.support_card_id == 30021 || b.support_card_id == 20021);
    let mut total_rb = borrow.map(|b| b.race_bonus).unwrap_or(0);
    let mut spd_cnt = i32::from(borrow.is_some_and(|b| b.type_name == "Speed"));
    let mut wit_cnt = i32::from(borrow.is_some_and(|b| b.type_name == "Wit"));

    for c in owned {
        if c.type_name == "Pal" || c.type_name == "Group" { has_pal_or_group = true; }
        if c.support_card_id == 30016 { has_creek = true; }
        if c.support_card_id == 30137 { has_30137 = true; }
        if c.support_card_id == 30052 { has_30052 = true; }
        if c.support_card_id == 10083 { has_10083 = true; }
        if c.support_card_id == 30036 { has_30036 = true; }
        if c.support_card_id == 30021 || c.support_card_id == 20021 { has_ura_pal = true; }
        total_rb += c.race_bonus;
        if c.type_name == "Speed" { spd_cnt += 1; }
        if c.type_name == "Wit" { wit_cnt += 1; }
    }

    if cat_index >= 2 && has_creek {
        bonus += 14.0;
    }
    if sid == 5 && has_30137 {
        bonus += 16.0;
    } else if sid == 3 {
        if has_30052 { bonus += 16.0; } else if has_10083 { bonus += 7.0; }
        if spd_cnt >= 2 && wit_cnt >= 2 { bonus += 4.0; }
    } else if sid == 4 {
        if total_rb >= 50 { bonus += 22.0; } else if total_rb >= 35 { bonus += 10.0; }
    } else if sid == 2 && has_30036 {
        bonus += 12.0;
    } else if sid == 1 && has_ura_pal {
        bonus += 8.0;
    } else if has_pal_or_group && sid != 4 {
        bonus += 5.0;
    }
    bonus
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
