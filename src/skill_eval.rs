use crate::i18n;
use crate::models::*;

#[derive(Clone, Debug, Default)]
pub struct SkillEvaluation {
    #[allow(dead_code)]
    pub skill_id: i32,
    pub is_compatible: bool,
    pub is_green_passive: bool,
    pub is_native_unique: bool,
    pub is_evolved_pink: bool,
    pub is_recovery: bool,
    pub is_gold_or_evolved: bool,
    pub is_concentration: bool,
    pub is_debuff: bool,
    pub is_sp_trap: bool,
    pub condition_prob: f64,
    pub wit_prob: f64,
    pub effective_proc_prob: f64,
    pub reliability: f64,
    pub base_trigger_pts: f64,
    pub race_perf_bonus: f64,
    pub expected_tt_score: f64,
    pub base_sp_cost: i32,
    pub total_sp_cost: i32,
    pub hint_lv3_sp_cost: i32,
    pub tt_per_100_sp: f64,
    pub value_tier: &'static str,
    pub compat_note: String,
}

pub fn wit_activation_rate(wit: i32) -> f64 {
    if wit <= 0 {
        return 0.20;
    }
    (1.0 - 90.0 / (wit as f64)).clamp(0.20, 0.98)
}

fn is_self_target(target_type: i32) -> bool {
    target_type == 0 || target_type == 1 || target_type == 11
}

fn extract_int_after(haystack: &str, prefix: &str) -> Option<i32> {
    let pos = haystack.find(prefix)?;
    let rest = &haystack[pos + prefix.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok()
}

pub fn parse_skill_compat(sk: &mut MasterSkill) {
    let cond = format!("{}|{}", sk.condition_1, sk.condition_2);
    sk.req_distance_type = extract_int_after(&cond, "distance_type==").unwrap_or(0);
    sk.req_ground_type = extract_int_after(&cond, "ground_type==").unwrap_or(0);
    sk.req_running_style = extract_int_after(&cond, "running_style==").unwrap_or(0);
}

fn branch_matches_category_and_style(branch: &str, cat_index: usize, style_id: i32) -> bool {
    if let Some(d) = extract_int_after(branch, "distance_type==") {
        let target_dist = if cat_index == 4 { 2 } else { (cat_index as i32) + 1 };
        if d > 0 && d != target_dist {
            return false;
        }
    }
    if let Some(g) = extract_int_after(branch, "ground_type==") {
        let target_g = if cat_index == 4 { 2 } else { 1 };
        if g > 0 && g != target_g {
            return false;
        }
    }
    if let Some(st) = extract_int_after(branch, "running_style==") {
        if st > 0 && st != style_id {
            return false;
        }
    }
    true
}

fn compatible_branches<'a>(sk: &'a MasterSkill, cat_index: usize, style_id: i32) -> Vec<String> {
    if !sk.precondition_1.is_empty() && !branch_matches_category_and_style(&sk.precondition_1, cat_index, style_id) {
        return Vec::new();
    }
    let mut branches: Vec<String> = Vec::new();
    let cond1 = sk.condition_1.trim();
    if cond1.is_empty() {
        branches.push(sk.precondition_1.clone());
    } else {
        for part in cond1.split('@') {
            if branch_matches_category_and_style(part, cat_index, style_id) {
                let merged = if sk.precondition_1.is_empty() {
                    part.to_string()
                } else {
                    format!("{}&{}", sk.precondition_1, part)
                };
                branches.push(merged);
            }
        }
    }
    if branches.is_empty() && !sk.condition_2.trim().is_empty() {
        for part in sk.condition_2.split('@') {
            if branch_matches_category_and_style(part, cat_index, style_id) {
                branches.push(part.to_string());
            }
        }
    }
    branches
}

fn evaluate_branch_prob(
    branch: &str,
    pool: &TrackPoolStats,
    style_id: i32,
    is_debuff: bool,
) -> (f64, bool, bool) {
    let mut prob: f64 = if is_debuff { 0.88 } else { 0.86 };
    let mut low_track_flag = false;
    let mut style_risk_flag = false;

    if let Some(rot) = extract_int_after(branch, "rotation==") {
        let r = match rot {
            1 => pool.right_ratio,
            2 => pool.left_ratio,
            _ => 0.25,
        };
        prob *= r.clamp(0.08, 0.92);
        if r < 0.40 {
            low_track_flag = true;
        }
    }

    if let Some(basis) = extract_int_after(branch, "is_basis_distance==") {
        let r = if basis == 1 {
            pool.standard_dist_ratio
        } else {
            1.0 - pool.standard_dist_ratio
        };
        prob *= r.clamp(0.05, 0.95);
        if r < 0.38 {
            low_track_flag = true;
        }
    }

    if let Some(tid) = extract_int_after(branch, "track_id==") {
        let r = pool.track_ratios.get(&tid).copied().unwrap_or(0.08);
        prob *= r.clamp(0.05, 0.85);
        low_track_flag = true;
    }

    if let Some(season) = extract_int_after(branch, "season==") {
        let _ = season;
        prob *= 0.25;
        low_track_flag = true;
    }

    if let Some(gc) = extract_int_after(branch, "ground_condition==") {
        let r = match gc {
            1 => 0.68,
            2 => 0.18,
            3 => 0.09,
            _ => 0.05,
        };
        prob *= r;
        if r < 0.40 {
            low_track_flag = true;
        }
    }

    if let Some(w) = extract_int_after(branch, "weather==") {
        let r = match w {
            1 => 0.56,
            2 => 0.26,
            3 => 0.14,
            _ => 0.04,
        };
        prob *= r;
        if r < 0.40 {
            low_track_flag = true;
        }
    }

    if let Some(post) = extract_int_after(branch, "post_number==") {
        let r = if post == 7 { 0.083 } else { 0.16 };
        prob *= r;
        low_track_flag = true;
    } else if branch.contains("post_number<=") || branch.contains("post_number>=") {
        prob *= 0.34;
        low_track_flag = true;
    }

    if branch.contains("order==1") {
        let r = match style_id {
            1 => 0.62,
            2 => 0.28,
            3 => 0.12,
            _ => 0.08,
        };
        prob *= r;
        if style_id >= 2 {
            style_risk_flag = true;
        }
    } else if branch.contains("order<=2") || branch.contains("order<=3") || branch.contains("order_rate<=30") {
        let r = match style_id {
            1 => 0.85,
            2 => 0.78,
            3 => 0.38,
            _ => 0.22,
        };
        prob *= r;
        if style_id >= 3 {
            style_risk_flag = true;
        }
    } else if branch.contains("order>=6") || branch.contains("order>=7") || branch.contains("order_rate>=60") {
        let r = match style_id {
            1 => 0.08,
            2 => 0.22,
            3 => 0.76,
            _ => 0.88,
        };
        prob *= r;
        if style_id <= 2 {
            style_risk_flag = true;
        }
    } else if branch.contains("order>=4") || branch.contains("order>=5") || branch.contains("order_rate>=50") {
        let r = match style_id {
            1 => 0.12,
            2 => 0.42,
            3 => 0.84,
            _ => 0.88,
        };
        prob *= r;
        if style_id == 1 {
            style_risk_flag = true;
        }
    } else if branch.contains("order<=") || branch.contains("order_rate<=") || branch.contains("order_rate>=") {
        prob *= 0.82;
    }

    if branch.contains("blocked_side") || branch.contains("temptation") || branch.contains("overtake_target") || branch.contains("compete_fight") {
        prob *= 0.64;
    }

    if !low_track_flag
        && !style_risk_flag
        && (branch.contains("all_corner_random")
            || branch.contains("straight_random")
            || branch.contains("phase_random")
            || branch.contains("is_finalcorner"))
    {
        prob = prob.max(0.89);
    }

    if branch.trim().is_empty() || branch.contains("always==1") {
        prob = 0.97;
    }

    (prob.clamp(0.05, 0.98), low_track_flag, style_risk_flag)
}

pub fn evaluate_skill_default(master: &MasterData, skill_id: i32, cat_index: usize, style_id: i32) -> SkillEvaluation {
    evaluate_skill(master, skill_id, cat_index, style_id, 950, 3, 1)
}

pub fn evaluate_skill(
    master: &MasterData,
    skill_id: i32,
    cat_index: usize,
    style_id: i32,
    wit: i32,
    chara_rarity: i32,
    skill_level: i32,
) -> SkillEvaluation {
    let mut res = SkillEvaluation {
        skill_id,
        value_tier: "B",
        ..Default::default()
    };

    let Some(sk) = master.skills.get(&skill_id) else {
        res.is_compatible = true;
        res.condition_prob = 0.80;
        res.wit_prob = wit_activation_rate(wit);
        res.effective_proc_prob = res.condition_prob * res.wit_prob;
        res.reliability = res.effective_proc_prob;
        res.base_trigger_pts = 500.0;
        res.race_perf_bonus = 70.0;
        res.expected_tt_score = res.base_trigger_pts * res.effective_proc_prob;
        res.total_sp_cost = 160;
        res.base_sp_cost = 160;
        res.hint_lv3_sp_cost = 112;
        res.tt_per_100_sp = (res.expected_tt_score * 100.0) / 160.0;
        return res;
    };

    let branches = compatible_branches(sk, cat_index, style_id);
    if branches.is_empty() {
        return res;
    }

    res.is_compatible = true;
    res.base_sp_cost = sk.base_sp_cost;
    res.total_sp_cost = sk.total_sp_cost;
    let wit_rate = wit_activation_rate(wit);

    let abilities = [
        (sk.ability_type_1_1, sk.float_ability_value_1_1, sk.target_type_1_1),
        (sk.ability_type_1_2, sk.float_ability_value_1_2, sk.target_type_1_2),
        (sk.ability_type_1_3, sk.float_ability_value_1_3, sk.target_type_1_3),
        (sk.ability_type_2_1, sk.float_ability_value_2_1, sk.target_type_2_1),
    ];

    res.is_recovery = abilities
        .iter()
        .any(|&(at, fv, tt)| at == 9 && fv > 0 && is_self_target(tt));
    res.is_concentration = abilities.iter().any(|&(at, _, _)| at == 10);
    res.is_debuff = (30000..=39999).contains(&sk.icon_id)
        || abilities.iter().any(|&(at, fv, tt)| at == 13 || (!is_self_target(tt) && fv != 0));

    if (10000..200000).contains(&skill_id) && (3..=5).contains(&sk.rarity) {
        res.is_native_unique = true;
        res.wit_prob = 1.0;
        let lv = skill_level.clamp(1, 10);
        let base = if chara_rarity >= 3 || sk.rarity >= 4 { 2000.0 } else { 1500.0 };
        res.base_trigger_pts = if lv <= 1 {
            base
        } else {
            base + 200.0 + ((lv - 2) as f64) * 100.0
        };
        res.race_perf_bonus = 320.0;
    } else if (900000..1000000).contains(&skill_id) {
        res.wit_prob = wit_rate;
        res.base_trigger_pts = 500.0;
        res.race_perf_bonus = 110.0;
    } else if sk.rarity >= 6 {
        res.is_evolved_pink = true;
        res.is_gold_or_evolved = true;
        res.wit_prob = wit_rate;
        res.base_trigger_pts = 1200.0;
        res.race_perf_bonus = 380.0;
    } else if sk.rarity == 2 {
        res.is_gold_or_evolved = true;
        res.wit_prob = wit_rate;
        res.base_trigger_pts = 1200.0;
        res.race_perf_bonus = 200.0;
    } else if sk.skill_category == 5 || (10000..20000).contains(&sk.icon_id) {
        res.is_green_passive = true;
        res.wit_prob = 1.0;
        res.base_trigger_pts = 500.0;
        res.race_perf_bonus = 70.0;
    } else {
        res.wit_prob = wit_rate;
        res.base_trigger_pts = 500.0;
        res.race_perf_bonus = 80.0;
    }

    res.is_sp_trap = sk.rarity == 1 && sk.group_rate >= 2 && sk.total_sp_cost > sk.base_sp_cost && sk.base_sp_cost > 0;

    let pool = &master.track_pools[cat_index.min(4)];
    let mut best_cond = 0.0_f64;
    let mut any_low_track = false;
    let mut any_style_risk = false;
    for b in &branches {
        let (p, low_t, st_r) = evaluate_branch_prob(b, pool, style_id, res.is_debuff);
        if p > best_cond {
            best_cond = p;
            any_low_track = low_t;
            any_style_risk = st_r;
        }
    }

    res.condition_prob = best_cond.clamp(0.05, 0.98);
    res.effective_proc_prob = (res.condition_prob * res.wit_prob).clamp(0.05, 0.98);
    res.reliability = res.effective_proc_prob;

    let mut survival_bonus = 0.0;
    if res.is_recovery && (cat_index == 2 || cat_index == 3) {
        survival_bonus = if cat_index == 3 {
            if res.is_gold_or_evolved { 260.0 } else { 90.0 }
        } else if res.is_gold_or_evolved {
            140.0
        } else {
            50.0
        };
    }

    res.expected_tt_score = res.base_trigger_pts * res.effective_proc_prob + survival_bonus;

    let eff_sp = if res.is_native_unique {
        0.0
    } else if res.total_sp_cost > 0 {
        res.total_sp_cost as f64
    } else if res.is_gold_or_evolved {
        340.0
    } else {
        160.0
    };
    if res.total_sp_cost == 0 && !res.is_native_unique {
        res.total_sp_cost = eff_sp as i32;
        if res.base_sp_cost == 0 {
            res.base_sp_cost = res.total_sp_cost;
        }
    }
    res.hint_lv3_sp_cost = if res.is_native_unique {
        0
    } else {
        (eff_sp * 0.70).round() as i32
    };
    res.tt_per_100_sp = if eff_sp > 0.0 {
        (res.expected_tt_score * 100.0) / eff_sp
    } else {
        0.0
    };

    res.value_tier = if res.is_native_unique {
        "Free"
    } else if res.is_sp_trap {
        "C"
    } else if res.tt_per_100_sp >= 310.0 || (res.is_recovery && cat_index >= 2 && res.tt_per_100_sp >= 250.0) {
        "S"
    } else if res.tt_per_100_sp >= 240.0 {
        "A"
    } else if res.tt_per_100_sp >= 170.0 {
        "B"
    } else {
        "C"
    };

    res.compat_note = if res.is_sp_trap {
        i18n::t("skill.compat.sp_trap")
    } else if any_style_risk {
        i18n::t("skill.compat.style_risk")
    } else if any_low_track {
        i18n::tf("skill.compat.low_track", &[&((res.condition_prob * 100.0).round() as i32).to_string()])
    } else if res.is_concentration {
        i18n::t("skill.compat.start_dash")
    } else if res.is_recovery && cat_index >= 2 {
        i18n::t("skill.compat.core_recovery")
    } else if res.is_debuff && res.condition_prob >= 0.80 {
        i18n::t("skill.compat.debuff_stable")
    } else if res.condition_prob >= 0.90 && res.tt_per_100_sp >= 280.0 {
        i18n::t("skill.compat.universal")
    } else {
        String::new()
    };

    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_tt_points_official_curve() {
        let mut master = MasterData::default();
        master.skills.insert(
            100011,
            MasterSkill {
                skill_id: 100011,
                rarity: 4,
                ..Default::default()
            },
        );
        let lv1 = evaluate_skill(&master, 100011, 0, 1, 1000, 3, 1);
        let lv2 = evaluate_skill(&master, 100011, 0, 1, 1000, 3, 2);
        let lv3 = evaluate_skill(&master, 100011, 0, 1, 1000, 3, 3);
        let lv5 = evaluate_skill(&master, 100011, 0, 1, 1000, 3, 5);
        assert_eq!(lv1.base_trigger_pts as i32, 2000);
        assert_eq!(lv2.base_trigger_pts as i32, 2200);
        assert_eq!(lv3.base_trigger_pts as i32, 2300);
        assert_eq!(lv5.base_trigger_pts as i32, 2500);

        master.skills.insert(
            100021,
            MasterSkill {
                skill_id: 100021,
                rarity: 3,
                ..Default::default()
            },
        );
        let low1 = evaluate_skill(&master, 100021, 0, 1, 1000, 2, 1);
        let low2 = evaluate_skill(&master, 100021, 0, 1, 1000, 2, 2);
        assert_eq!(low1.base_trigger_pts as i32, 1500);
        assert_eq!(low2.base_trigger_pts as i32, 1700);
    }

    #[test]
    fn ability_type_recovery_concentration_and_sp_trap() {
        let mut master = MasterData::default();
        master.skills.insert(
            200351,
            MasterSkill {
                skill_id: 200351,
                rarity: 2,
                group_id: 20035,
                group_rate: 2,
                ability_type_1_1: 9,
                float_ability_value_1_1: 550,
                target_type_1_1: 1,
                base_sp_cost: 170,
                total_sp_cost: 340,
                ..Default::default()
            },
        );
        master.skills.insert(
            100201111,
            MasterSkill {
                skill_id: 100201111,
                rarity: 6,
                ability_type_1_1: 10,
                base_sp_cost: 140,
                total_sp_cost: 280,
                ..Default::default()
            },
        );
        master.skills.insert(
            200011,
            MasterSkill {
                skill_id: 200011,
                rarity: 1,
                group_id: 20001,
                group_rate: 2,
                skill_category: 5,
                icon_id: 10011,
                base_sp_cost: 110,
                total_sp_cost: 200,
                condition_1: "rotation==1".to_string(),
                ..Default::default()
            },
        );
        master.track_pools[0].right_ratio = 0.70;

        let rec = evaluate_skill(&master, 200351, 3, 2, 1000, 3, 1);
        assert!(rec.is_recovery);
        assert!(rec.is_gold_or_evolved);

        let conc = evaluate_skill(&master, 100201111, 0, 1, 1000, 3, 1);
        assert!(conc.is_concentration);
        assert!(conc.is_evolved_pink);

        let trap = evaluate_skill(&master, 200011, 0, 1, 1000, 3, 1);
        assert!(trap.is_sp_trap);
        assert_eq!(trap.value_tier, "C");
    }
}
