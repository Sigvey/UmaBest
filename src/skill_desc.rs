use crate::i18n;
use crate::models::*;
use crate::skill_eval::SkillEvaluation;

fn is_enemy_target(target_type: i32) -> bool {
    target_type != 0 && target_type != 1 && target_type != 11
}

pub fn get_skill_type_label(sk: &MasterSkill) -> String {
    let ic = sk.icon_id;
    let key = if (10010..=10019).contains(&ic) {
        "skill_type.passive_speed"
    } else if (10020..=10029).contains(&ic) {
        "skill_type.passive_stamina"
    } else if (10030..=10039).contains(&ic) {
        "skill_type.passive_power"
    } else if (10040..=10049).contains(&ic) {
        "skill_type.passive_guts"
    } else if (10050..=10059).contains(&ic) {
        "skill_type.passive_wit"
    } else if (10000..20000).contains(&ic) {
        "skill_type.passive"
    } else if (20010..=20019).contains(&ic) {
        "skill_type.speed"
    } else if (20020..=20029).contains(&ic) {
        "skill_type.recovery"
    } else if (20040..=20049).contains(&ic) {
        "skill_type.accel"
    } else if (20050..=20059).contains(&ic) {
        if sk.ability_type_1_1 == 10 {
            "skill_type.start"
        } else {
            "skill_type.positioning"
        }
    } else if (20060..=20099).contains(&ic) {
        "skill_type.lane"
    } else if (30000..=39999).contains(&ic) {
        "skill_type.debuff"
    } else {
        match sk.ability_type_1_1 {
            1..=5 => "skill_type.passive",
            8 => "skill_type.fov",
            9 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "skill_type.debuff"
                } else {
                    "skill_type.recovery"
                }
            }
            10 => "skill_type.start",
            13 => "skill_type.debuff",
            21 | 22 | 27 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "skill_type.debuff"
                } else {
                    "skill_type.speed"
                }
            }
            28 => "skill_type.lane",
            31 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "skill_type.debuff"
                } else {
                    "skill_type.accel"
                }
            }
            _ => "skill_type.generic",
        }
    };
    i18n::t(key)
}

fn fmt_dec(val: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, val);
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        trimmed.to_string()
    } else {
        s
    }
}

fn format_single_ability(ability_type: i32, float_val: i32, target_type: i32) -> String {
    if ability_type <= 0 {
        return String::new();
    }
    let enemy = is_enemy_target(target_type);
    match ability_type {
        1..=5 => {
            let stat_name = match ability_type {
                1 => "Speed",
                2 => "Stamina",
                3 => "Power",
                4 => "Guts",
                _ => "Wit",
            };
            let delta = (float_val as f64) / 10000.0;
            if delta >= 0.0 {
                format!("{} +{}", stat_name, fmt_dec(delta, 1))
            } else {
                format!("{} {}", stat_name, fmt_dec(delta, 1))
            }
        }
        6 => i18n::t("skill_desc.runaway"),
        8 => {
            let v = fmt_dec(((float_val as f64) / 10000.0).abs(), 2);
            i18n::tf("skill_desc.fov_up", &[&v])
        }
        9 => {
            let pct = (float_val as f64) / 100.0;
            if float_val < 0 || enemy {
                let v = fmt_dec(pct.abs(), 1);
                i18n::tf("skill_desc.stamina_drain", &[&v])
            } else {
                let v = fmt_dec(pct, 1);
                i18n::tf("skill_desc.stamina_heal", &[&v])
            }
        }
        10 => {
            let v = fmt_dec((float_val as f64) / 10000.0, 2);
            i18n::tf("skill_desc.start_delay", &[&v])
        }
        13 => i18n::t("skill_desc.rushed"),
        21 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                let s = fmt_dec(v.abs(), 2);
                i18n::tf("skill_desc.speed_down", &[&s])
            } else {
                let s = fmt_dec(v, 2);
                i18n::tf("skill_desc.speed_instant", &[&s])
            }
        }
        22 | 27 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                let s = fmt_dec(v.abs(), 2);
                i18n::tf("skill_desc.target_speed_down", &[&s])
            } else {
                let s = fmt_dec(v, 2);
                i18n::tf("skill_desc.target_speed_up", &[&s])
            }
        }
        28 => {
            let s = fmt_dec(((float_val as f64) / 10000.0).abs(), 3);
            i18n::tf("skill_desc.lane_speed", &[&s])
        }
        31 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                let s = fmt_dec(v.abs(), 2);
                i18n::tf("skill_desc.accel_down", &[&s])
            } else {
                let s = fmt_dec(v, 2);
                i18n::tf("skill_desc.accel_up", &[&s])
            }
        }
        _ => {
            let id_s = ability_type.to_string();
            i18n::tf("skill_desc.effect_fallback", &[&id_s])
        }
    }
}

fn format_duration(float_time: i32, suppress_zero: bool) -> String {
    if float_time < 0 {
        i18n::t("skill_desc.dur_permanent")
    } else if float_time > 0 {
        let s = fmt_dec((float_time as f64) / 10000.0, 1);
        i18n::tf("skill_desc.dur_sec", &[&s])
    } else if suppress_zero {
        String::new()
    } else {
        i18n::t("skill_desc.dur_instant")
    }
}

pub fn format_effects(sk: &MasterSkill) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (at, fv, tt) in [
        (sk.ability_type_1_1, sk.float_ability_value_1_1, sk.target_type_1_1),
        (sk.ability_type_1_2, sk.float_ability_value_1_2, sk.target_type_1_2),
        (sk.ability_type_1_3, sk.float_ability_value_1_3, sk.target_type_1_3),
    ] {
        let s = format_single_ability(at, fv, tt);
        if !s.is_empty() && !parts.contains(&s) {
            parts.push(s);
        }
    }

    let mut all_blocks: Vec<String> = Vec::new();
    if !parts.is_empty() {
        let mut block = parts.join(", ");
        let is_stat_passive = (1..=5).contains(&sk.ability_type_1_1) && sk.ability_type_1_2 == 0;
        let dur = format_duration(sk.float_ability_time_1, is_stat_passive);
        if !dur.is_empty() {
            block.push_str(&format!(" ({})", dur));
        }
        all_blocks.push(block);
    }

    if sk.ability_type_2_1 > 0 {
        let p21 = format_single_ability(sk.ability_type_2_1, sk.float_ability_value_2_1, sk.target_type_2_1);
        if !p21.is_empty() {
            let same = sk.ability_type_2_1 == sk.ability_type_1_1
                && sk.float_ability_value_2_1 == sk.float_ability_value_1_1
                && sk.target_type_2_1 == sk.target_type_1_1
                && sk.float_ability_time_2 == sk.float_ability_time_1;
            if !same {
                let is_stat2 = (1..=5).contains(&sk.ability_type_2_1);
                let dur2 = format_duration(sk.float_ability_time_2, is_stat2);
                let block2 = if dur2.is_empty() { p21 } else { format!("{} ({})", p21, dur2) };
                if !all_blocks.contains(&block2) {
                    all_blocks.push(block2);
                }
            }
        }
    }

    if all_blocks.is_empty() {
        if sk.description.is_empty() {
            i18n::t("skill_desc.special_race_effect")
        } else {
            sk.description.clone()
        }
    } else {
        all_blocks.join(" · ")
    }
}

pub fn format_conditions(sk: &MasterSkill) -> String {
    let mut raw_exprs: Vec<&str> = Vec::new();
    if !sk.precondition_1.is_empty() {
        raw_exprs.push(&sk.precondition_1);
    }
    if !sk.condition_1.is_empty() {
        raw_exprs.push(&sk.condition_1);
    }
    if !sk.condition_2.is_empty() && sk.condition_2 != sk.condition_1 {
        raw_exprs.push(&sk.condition_2);
    }

    let or_sep = i18n::t("skill_desc.or_sep");
    let mut branches: Vec<String> = Vec::new();
    for expr in raw_exprs {
        let mut branch_texts: Vec<String> = Vec::new();
        for or_part in expr.split('@') {
            if branch_texts.len() >= 2 {
                break;
            }
            let parsed = parse_and_clause(or_part);
            if !parsed.is_empty() && !branch_texts.contains(&parsed) {
                branch_texts.push(parsed);
            }
        }
        if !branch_texts.is_empty() {
            let joined = branch_texts.join(&or_sep);
            if !branches.contains(&joined) {
                branches.push(joined);
            }
        }
    }

    if branches.is_empty() {
        i18n::t("skill_desc.no_strict_cond")
    } else {
        branches.join(" · ")
    }
}

fn parse_and_clause(clause: &str) -> String {
    if clause.is_empty() {
        return String::new();
    }
    let mut list: Vec<String> = Vec::new();
    for tok in clause.split('&') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let txt = translate_token(t);
        if !txt.is_empty() && !list.contains(&txt) {
            list.push(txt);
        }
    }
    list.join(", ")
}

fn phase_name(phase: i32) -> String {
    match phase {
        0 => i18n::t("phase.0"),
        1 => i18n::t("phase.1"),
        2 => i18n::t("phase.2"),
        3 => i18n::t("phase.3"),
        _ => i18n::t("phase.other"),
    }
}

fn parse_suffix_int(t: &str, prefix: &str) -> Option<i32> {
    t.strip_prefix(prefix).and_then(|s| s.parse::<i32>().ok())
}

fn translate_token(t: &str) -> String {
    match t {
        "always==1" => return i18n::t("cond.always"),
        "is_lastspurt==1" => return i18n::t("cond.lastspurt"),
        "is_finalcorner==1" => return i18n::t("cond.finalcorner"),
        "is_finalcorner_random==1" => return i18n::t("cond.finalcorner_random"),
        "is_finalcorner_laterhalf==1" => return i18n::t("cond.finalcorner_laterhalf"),
        "all_corner_random==1" => return i18n::t("cond.all_corner_random"),
        "straight_random==1" => return i18n::t("cond.straight_random"),
        "corner!=0" | "corner>=1" => return i18n::t("cond.corner"),
        "corner==0" => return i18n::t("cond.straight"),
        "slope==1" => return i18n::t("cond.slope_up"),
        "slope==2" => return i18n::t("cond.slope_down"),
        "is_overtake==1" => return i18n::t("cond.overtake"),
        "blocked_front==1" => return i18n::t("cond.blocked"),
        "temptation_count==0" => return i18n::t("cond.no_rushed"),
        "is_basis_distance==1" => return i18n::t("cond.basis_dist"),
        "is_basis_distance==0" => return i18n::t("cond.non_basis_dist"),
        "rotation==1" => return i18n::t("cond.rot_right"),
        "rotation==2" => return i18n::t("cond.rot_left"),
        _ => {}
    }

    if t.starts_with("overtake_target") {
        return i18n::t("cond.overtake_target");
    }
    if t.starts_with("change_order_onetime<0") {
        return i18n::t("cond.pass_rival");
    }
    if t.starts_with("change_order_onetime>0") {
        return i18n::t("cond.overtaken");
    }
    if t.starts_with("blocked_side_continuetime") {
        return i18n::t("cond.blocked");
    }

    if let Some(v) = parse_suffix_int(t, "distance_type==") {
        return match v {
            1 => i18n::t("cat.sprint"),
            2 => i18n::t("cat.mile"),
            3 => i18n::t("cat.medium"),
            4 => i18n::t("cat.long"),
            _ => String::new(),
        };
    }
    if let Some(v) = parse_suffix_int(t, "ground_type==") {
        return match v {
            1 => i18n::t("cond.ground_turf"),
            2 => i18n::t("cond.ground_dirt"),
            _ => String::new(),
        };
    }
    if let Some(v) = parse_suffix_int(t, "running_style==") {
        return match v {
            1 => i18n::t("cond.style_1"),
            2 => i18n::t("cond.style_2"),
            3 => i18n::t("cond.style_3"),
            4 => i18n::t("cond.style_4"),
            _ => String::new(),
        };
    }
    if let Some(p) = parse_suffix_int(t, "phase_firsthalf_random==") {
        let ph = phase_name(p);
        return i18n::tf("cond.phase_firsthalf", &[&ph]);
    }
    if let Some(p) = parse_suffix_int(t, "phase_laterhalf_random==") {
        let ph = phase_name(p);
        return i18n::tf("cond.phase_laterhalf", &[&ph]);
    }
    if let Some(p) = parse_suffix_int(t, "phase_random==") {
        let ph = phase_name(p);
        return i18n::tf("cond.phase_random", &[&ph]);
    }
    if let Some(p) = parse_suffix_int(t, "phase==") {
        return phase_name(p);
    }
    if let Some(p) = parse_suffix_int(t, "phase>=") {
        let ph = phase_name(p);
        return i18n::tf("cond.phase_from", &[&ph]);
    }
    if let Some(v) = parse_suffix_int(t, "order==") {
        return if v == 1 {
            i18n::t("cond.order_1st")
        } else {
            let s = v.to_string();
            i18n::tf("cond.order_nth", &[&s])
        };
    }
    if let Some(v) = parse_suffix_int(t, "order<=") {
        let s = v.to_string();
        return i18n::tf("cond.order_le", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "order>=") {
        let s = v.to_string();
        return i18n::tf("cond.order_ge", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate<=") {
        let s = v.to_string();
        return i18n::tf("cond.order_rate_le", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate>=") {
        let bottom = (100 - v).max(1).to_string();
        let vs = v.to_string();
        return i18n::tf("cond.order_rate_ge", &[&bottom, &vs]);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate>") {
        let s = v.to_string();
        return i18n::tf("cond.order_rate_gt", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "distance_rate>=") {
        let s = v.to_string();
        return i18n::tf("cond.dist_rate_ge", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "distance_rate<=") {
        let s = v.to_string();
        return i18n::tf("cond.dist_rate_le", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "remain_distance<=") {
        let s = v.to_string();
        return i18n::tf("cond.remain_le", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "remain_distance>=") {
        let s = v.to_string();
        return i18n::tf("cond.remain_ge", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "hp_per<=") {
        let s = v.to_string();
        return i18n::tf("cond.hp_le", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "bashin_diff_infront<=").or_else(|| parse_suffix_int(t, "bashin_diff_behind<=")) {
        let s = v.to_string();
        return i18n::tf("cond.rival_near", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "near_count>=") {
        let s = v.to_string();
        return i18n::tf("cond.near_count", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "activate_count_all>=") {
        let s = v.to_string();
        return i18n::tf("cond.activate_count", &[&s]);
    }
    if let Some(v) = parse_suffix_int(t, "ground_condition==") {
        let gc = match v {
            1 => "Firm",
            2 => "Good",
            3 => "Soft",
            _ => "Heavy",
        };
        return i18n::tf("cond.ground_cond", &[gc]);
    }
    if let Some(v) = parse_suffix_int(t, "weather==") {
        let w = match v {
            1 => i18n::t("cond.weather_1"),
            2 => i18n::t("cond.weather_2"),
            3 => i18n::t("cond.weather_3"),
            _ => i18n::t("cond.weather_4"),
        };
        return i18n::tf("cond.weather_fmt", &[&w]);
    }
    if let Some(v) = parse_suffix_int(t, "season==") {
        let s = match v {
            1 => i18n::t("cond.season_1"),
            2 => i18n::t("cond.season_2"),
            3 => i18n::t("cond.season_3"),
            _ => i18n::t("cond.season_4"),
        };
        return i18n::tf("cond.season_fmt", &[&s]);
    }
    String::new()
}

pub fn populate_skill_item(item: &mut RecommendedSkillItem, sk: Option<&MasterSkill>, ev: Option<&SkillEvaluation>) {
    if let Some(skill) = sk {
        item.icon_id = skill.icon_id;
        item.group_id = skill.group_id;
        item.skill_type_label = get_skill_type_label(skill);
        item.effects_text = format_effects(skill);
        item.conditions_text = format_conditions(skill);
    } else {
        item.icon_id = 0;
        item.group_id = 0;
        item.skill_type_label = i18n::t("skill_type.generic");
        item.effects_text = i18n::t("skill_desc.no_effect_data");
        item.conditions_text = i18n::t("skill_desc.no_strict_cond");
    }

    if let Some(e) = ev {
        item.base_trigger_pts = e.base_trigger_pts.round() as i32;
        item.condition_pct = (e.condition_prob * 100.0).round() as i32;
        item.wit_pct = (e.wit_prob * 100.0).round() as i32;
        item.no_wit_check = e.is_native_unique || e.is_green_passive;
        item.base_sp_cost = e.base_sp_cost;
        item.total_sp_cost = e.total_sp_cost;
        item.hint_lv3_sp_cost = e.hint_lv3_sp_cost;
        item.tt_per_100_sp = e.tt_per_100_sp.round() as i32;
        item.value_tier = e.value_tier.to_string();
        item.compat_note = e.compat_note.clone();
        item.is_sp_trap = e.is_sp_trap;
    } else {
        item.base_trigger_pts = 500;
        item.condition_pct = 80;
        item.wit_pct = 90;
        item.no_wit_check = false;
        item.value_tier = "B".to_string();
    }

    let wit_note = if item.no_wit_check {
        i18n::t("skill_desc.wit_none")
    } else {
        let wp = item.wit_pct.to_string();
        i18n::tf("skill_desc.wit_req", &[&wp])
    };
    item.human_description = i18n::tf(
        "skill_desc.human_fmt",
        &[&item.effects_text, &item.conditions_text, &wit_note],
    );
}
