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
    pub condition_prob: f64,
    pub wit_prob: f64,
    pub effective_proc_prob: f64,
    pub reliability: f64,
    pub base_trigger_pts: f64,
    pub race_perf_bonus: f64,
    pub expected_tt_score: f64,
}

pub fn wit_activation_rate(wit: i32) -> f64 {
    if wit <= 0 {
        return 0.20;
    }
    (1.0 - 90.0 / (wit as f64)).clamp(0.20, 0.98)
}

fn extract_int_after(haystack: &str, prefix: &str) -> i32 {
    if let Some(pos) = haystack.find(prefix) {
        let rest = &haystack[pos + prefix.len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(v) = digits.parse::<i32>() {
            return v;
        }
    }
    0
}

pub fn parse_skill_compat(sk: &mut MasterSkill) {
    let cond = format!("{}|{}", sk.condition_1, sk.condition_2);
    sk.req_distance_type = extract_int_after(&cond, "distance_type==");
    sk.req_ground_type = extract_int_after(&cond, "ground_type==");
    sk.req_running_style = extract_int_after(&cond, "running_style==");
}

fn matches_category_and_style(sk: &MasterSkill, cat_index: usize, style_id: i32) -> bool {
    if sk.req_distance_type > 0 {
        let target_dist = if cat_index == 4 { 2 } else { (cat_index as i32) + 1 };
        if cat_index == 4 {
            if sk.req_distance_type != 1 && sk.req_distance_type != 2 {
                return false;
            }
        } else if sk.req_distance_type != target_dist {
            return false;
        }
    }
    if sk.req_ground_type > 0 {
        let target_g = if cat_index == 4 { 2 } else { 1 };
        if sk.req_ground_type != target_g {
            return false;
        }
    }
    if sk.req_running_style > 0 && sk.req_running_style != style_id {
        return false;
    }
    true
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
        return res;
    };

    if !matches_category_and_style(sk, cat_index, style_id) {
        return res;
    }

    res.is_compatible = true;
    let wit_rate = wit_activation_rate(wit);

    if (10000..200000).contains(&skill_id) && (3..=5).contains(&sk.rarity) {
        res.is_native_unique = true;
        res.wit_prob = 1.0;
        let lv_bonus_steps = (skill_level - 1).clamp(0, 5);
        res.base_trigger_pts = if chara_rarity >= 3 || sk.rarity >= 4 {
            2000.0 + (lv_bonus_steps as f64) * 200.0
        } else {
            1500.0 + (lv_bonus_steps as f64) * 100.0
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

    let cond = format!("{}|{}", sk.condition_1, sk.condition_2);
    let mut cond_prob: f64 = 0.86;
    if cond.contains("ground_condition") || cond.contains("weather") || cond.contains("season") {
        cond_prob *= 0.42;
    }
    if cond.contains("rotation") || cond.contains("course_id") || cond.contains("track_id") {
        cond_prob *= 0.45;
    }
    if cond.contains("blocked_side") || cond.contains("temptation") || cond.contains("overtake_target") {
        cond_prob *= 0.65;
    }
    if cond.contains("order==1") {
        cond_prob *= if style_id == 1 { 0.72 } else { 0.35 };
    } else if cond.contains("order<=") || cond.contains("order_rate") {
        cond_prob *= 0.84;
    }
    if cond.contains("all_corner_random")
        || cond.contains("straight_random")
        || cond.contains("phase_random")
        || cond.contains("is_finalcorner")
        || cond.contains("running_style==")
    {
        cond_prob = cond_prob.max(0.88);
    }
    if sk.condition_1.is_empty() || cond.contains("always==1") {
        cond_prob = 0.97;
    }
    cond_prob = cond_prob.clamp(0.18, 0.98);

    let name_low = sk.name.to_lowercase();
    res.is_recovery = name_low.contains("maestro")
        || name_low.contains("hydrate")
        || name_low.contains("recovery")
        || name_low.contains("gourmand")
        || name_low.contains("corner recovery")
        || name_low.contains("breath")
        || name_low.contains("calm")
        || name_low.contains("cooldown")
        || name_low.contains("relax")
        || name_low.contains("boon")
        || name_low.contains("rejuvenate");
    res.is_concentration = name_low.contains("concentration") || name_low.contains("focus");

    res.condition_prob = cond_prob;
    res.effective_proc_prob = (cond_prob * res.wit_prob).clamp(0.10, 0.98);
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
    res
}
