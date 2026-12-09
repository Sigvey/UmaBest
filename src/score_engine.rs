use crate::models::*;
use crate::skill_eval::{wit_activation_rate, SkillEvaluation};
use std::collections::HashMap;

pub fn compute_account_support_bonus_pct(account: &AccountData) -> (f64, f64) {
    if account.owned_supports.is_empty() {
        return (0.0, 1.15);
    }
    let mut sum = 0.0;
    for osc in &account.owned_supports {
        let rarity = osc.master.rarity;
        let lb = osc.limit_break as f64;
        if rarity == 3 {
            sum += 0.25 + lb * 0.14;
        } else if rarity == 2 {
            sum += 0.12 + lb * 0.08;
        } else {
            sum += 0.05 + lb * 0.04;
        }
    }
    let support_bonus_pct = (sum.min(55.0) * 10.0).round() / 10.0;
    let team_multiplier = ((1.0 + support_bonus_pct / 100.0 + 0.15) * 1000.0).round() / 1000.0;
    (support_bonus_pct, team_multiplier)
}

pub fn project_build_stats(
    mc: Option<&MasterCard>,
    rarity: i32,
    deck: Option<&SupportDeckPlan>,
    p1: Option<&LocalParentOption>,
    p2: Option<&UmaMoeCandidate>,
    cat_index: usize,
    scen: Option<&MasterScenario>,
) -> HashMap<String, i32> {
    let sid = scen.map(|s| s.scenario_id).unwrap_or(5);
    let r = rarity as f64;
    let mut spd = 760.0 + r * 15.0;
    let mut sta = (if cat_index == 3 { 760.0 } else if cat_index == 2 { 640.0 } else { 460.0 }) + r * 8.0;
    let mut pow = (if cat_index <= 1 || cat_index == 4 { 800.0 } else { 720.0 }) + r * 10.0;
    let mut gut = 430.0 + r * 6.0;
    let mut wit = 680.0 + r * 12.0;

    let mut total_race_bonus = 0;
    let mut goddess_lb = -1;
    let mut light_hello_lb = -1;
    let mut light_hello_r = 0;
    let mut riko_lb = -1;
    let mut riko_r = 0;
    let mut has_ura_pal = false;
    let mut link_chara_cards = 0;

    if let Some(dk) = deck {
        for c in &dk.cards {
            total_race_bonus += c.race_bonus;
            match c.support_card_id {
                30137 => goddess_lb = goddess_lb.max(c.limit_break),
                30052 => light_hello_lb = light_hello_lb.max(c.limit_break),
                10083 => light_hello_r = 1,
                30036 => riko_lb = riko_lb.max(c.limit_break),
                10060 => riko_r = 1,
                30021 | 20021 => has_ura_pal = true,
                _ => {}
            }
            if let Some(sc) = scen {
                if sc.link_chara_ids.contains(&c.chara_id) {
                    link_chara_cards += 1;
                }
            }
            let card_power = 0.72
                + (c.friendship_bonus as f64) * 0.011
                + (c.training_eff as f64) * 0.018
                + (c.mood_effect as f64) * 0.004
                + (c.specialty_priority as f64) * 0.002;
            match c.type_name.as_str() {
                "Speed" => {
                    spd += 95.0 * card_power;
                    pow += 24.0 * card_power;
                }
                "Stamina" => {
                    sta += 110.0 * card_power;
                    gut += 20.0 * card_power;
                }
                "Power" => {
                    pow += 105.0 * card_power;
                    sta += 28.0 * card_power;
                }
                "Guts" => {
                    gut += 85.0 * card_power;
                    spd += 25.0 * card_power;
                    pow += 22.0 * card_power;
                }
                "Wit" => {
                    wit += 115.0 * card_power;
                    spd += 22.0 * card_power;
                }
                _ => {
                    spd += 34.0 * card_power;
                    sta += 26.0 * card_power;
                    pow += 24.0 * card_power;
                    wit += 32.0 * card_power;
                }
            }

            if !c.stat_bonus_text.is_empty() && c.stat_bonus_text != "—" {
                if c.stat_bonus_text.contains("Spd") { spd += 24.0; }
                if c.stat_bonus_text.contains("Sta") { sta += 24.0; }
                if c.stat_bonus_text.contains("Pow") { pow += 24.0; }
                if c.stat_bonus_text.contains("Gut") { gut += 18.0; }
                if c.stat_bonus_text.contains("Wit") { wit += 24.0; }
            }
        }
    }

    if let Some(opt1) = p1 {
        add_blue_tag_bonuses(&opt1.blue_tags, &mut spd, &mut sta, &mut pow, &mut gut, &mut wit);
    }
    if let Some(opt2) = p2 {
        if !opt2.blue_tags.is_empty() {
            add_blue_tag_bonuses(&opt2.blue_tags, &mut spd, &mut sta, &mut pow, &mut gut, &mut wit);
        } else {
            if cat_index >= 2 { sta += 75.0; } else { pow += 65.0; }
            spd += 35.0;
        }
    } else {
        if cat_index >= 2 { sta += 75.0; } else { pow += 65.0; }
        spd += 35.0;
    }

    if sid == 5 {
        spd *= 1.16;
        sta *= 1.18;
        pow *= 1.24;
        gut *= 1.34;
        wit *= 1.12;
        if goddess_lb >= 0 {
            let gm_scale = 0.78 + (goddess_lb as f64) * 0.055;
            spd += 65.0 * gm_scale;
            sta += 75.0 * gm_scale;
            pow += 80.0 * gm_scale;
            gut += 90.0 * gm_scale;
            wit += 60.0 * gm_scale;
        }
    } else if sid == 3 {
        let gl_sta_mult = if cat_index == 2 || cat_index == 3 { 0.90 } else { 1.00 };
        spd *= 1.20;
        sta *= gl_sta_mult;
        pow *= 0.93;
        gut *= 0.88;
        wit *= 1.11;
        if light_hello_lb >= 0 {
            let gl_scale = 0.78 + (light_hello_lb as f64) * 0.055;
            let sta_flat = if cat_index == 2 || cat_index == 3 { 22.0 } else { 40.0 };
            spd += 70.0 * gl_scale;
            sta += sta_flat * gl_scale;
            pow += 30.0 * gl_scale;
            gut += 20.0 * gl_scale;
            wit += 65.0 * gl_scale;
        } else if light_hello_r > 0 {
            spd += 35.0;
            sta += 14.0;
            pow += 16.0;
            gut += 11.0;
            wit += 32.0;
        }
        let trainee_links = match (mc, scen) {
            (Some(m), Some(sc)) if sc.link_chara_ids.contains(&m.chara_id) => 1,
            _ => 0,
        };
        let eff_links = (link_chara_cards + trainee_links).min(2);
        if eff_links > 0 {
            let fl = eff_links as f64;
            spd += 28.0 * fl;
            pow += 16.0 * fl;
            wit += 26.0 * fl;
        }
    } else if sid == 4 {
        spd *= 0.92;
        sta *= 1.06;
        pow *= 0.90;
        gut *= 0.92;
        wit *= 1.04;
        let rb_factor = ((total_race_bonus as f64) / 50.0).min(1.25);
        spd += 35.0 * rb_factor;
        sta += 55.0 * rb_factor;
        pow += 35.0 * rb_factor;
        gut += 30.0 * rb_factor;
        wit += 45.0 * rb_factor;
    } else if sid == 2 {
        spd *= 0.96;
        sta *= 0.98;
        pow *= 0.98;
        gut *= 0.94;
        wit *= 1.05;
        if riko_lb >= 0 {
            let u_scale = 0.75 + (riko_lb as f64) * 0.0625;
            spd += 25.0 * u_scale;
            sta += 65.0 * u_scale;
            pow += 25.0 * u_scale;
            gut += 60.0 * u_scale;
            wit += 25.0 * u_scale;
        } else if riko_r > 0 {
            spd += 14.0;
            sta += 36.0;
            pow += 14.0;
            gut += 33.0;
            wit += 14.0;
        }
        let trainee_links = match (mc, scen) {
            (Some(m), Some(sc)) if sc.link_chara_ids.contains(&m.chara_id) => 1,
            _ => 0,
        };
        if link_chara_cards + trainee_links > 0 {
            spd += 18.0;
            sta += 18.0;
            pow += 18.0;
            wit += 18.0;
        }
    } else {
        spd *= 0.90;
        sta *= 0.90;
        pow *= 0.90;
        gut *= 0.88;
        wit *= 0.90;
        if has_ura_pal {
            spd += 28.0;
            sta += 22.0;
            pow += 22.0;
            gut += 18.0;
            wit += 25.0;
        }
    }

    if let Some(m) = mc {
        spd *= 1.0 + (m.talent_speed as f64) * 0.0045;
        sta *= 1.0 + (m.talent_stamina as f64) * 0.0045;
        pow *= 1.0 + (m.talent_pow as f64) * 0.0045;
        gut *= 1.0 + (m.talent_guts as f64) * 0.0045;
        wit *= 1.0 + (m.talent_wiz as f64) * 0.0045;
    }

    let cap_spd = scen.map(|s| s.cap_speed).unwrap_or(1500);
    let cap_sta = scen.map(|s| s.cap_stamina).unwrap_or(1400);
    let cap_pow = scen.map(|s| s.cap_power).unwrap_or(1500);
    let cap_gut = scen.map(|s| s.cap_guts).unwrap_or(1300);
    let cap_wit = scen.map(|s| s.cap_wit).unwrap_or(1300);

    let mut stats = HashMap::new();
    stats.insert("Speed".to_string(), clamp_int(spd, 400, cap_spd));
    stats.insert("Stamina".to_string(), clamp_int(sta, 320, cap_sta));
    stats.insert("Power".to_string(), clamp_int(pow, 350, cap_pow));
    stats.insert("Guts".to_string(), clamp_int(gut, 280, cap_gut));
    stats.insert("Wit".to_string(), clamp_int(wit, 350, cap_wit));
    stats
}

pub fn estimate_skill_budget_count(
    deck: Option<&SupportDeckPlan>,
    scen: Option<&MasterScenario>,
    trainee: Option<&MasterCard>,
) -> i32 {
    let sid = scen.map(|s| s.scenario_id).unwrap_or(5);
    let mut total_sp = 0.0;
    let mut total_hints = 0.0;
    let mut total_rb = 0.0;
    let mut has_30137 = false;
    let mut has_30052 = false;
    let mut has_10083 = false;
    let mut has_30036 = false;

    if let Some(dk) = deck {
        for c in &dk.cards {
            total_sp += c.skill_point_bonus as f64;
            total_hints += c.hint_levels as f64;
            total_rb += c.race_bonus as f64;
            match c.support_card_id {
                30137 => has_30137 = true,
                30052 => has_30052 = true,
                10083 => has_10083 = true,
                30036 => has_30036 = true,
                _ => {}
            }
        }
    }

    let trainee_is_link = match (trainee, scen) {
        (Some(t), Some(sc)) => sc.link_chara_ids.contains(&t.chara_id),
        _ => false,
    };

    if sid == 3 {
        let gl = 15.2
            + if has_30052 { 3.2 } else if has_10083 { 1.4 } else { 0.0 }
            + if trainee_is_link { 0.8 } else { 0.0 }
            + total_sp * 0.72
            + total_hints * 0.24
            + total_rb * 0.03;
        return clamp_int(gl, 14, 21);
    }
    if sid == 4 {
        let mant = 11.5 + total_rb * 0.08 + total_sp * 0.50 + total_hints * 0.18;
        return clamp_int(mant, 11, 18);
    }
    if sid == 5 {
        let gm = 13.2
            + if has_30137 { 2.0 } else { 0.0 }
            + total_sp * 0.70
            + total_hints * 0.22
            + total_rb * 0.04;
        return clamp_int(gm, 12, 18);
    }
    if sid == 2 {
        let uc = 11.0
            + if has_30036 || trainee_is_link { 0.8 } else { 0.0 }
            + total_sp * 0.65
            + total_hints * 0.20
            + total_rb * 0.04;
        return clamp_int(uc, 10, 15);
    }
    let ura = 10.0 + total_sp * 0.60 + total_hints * 0.20 + total_rb * 0.04;
    clamp_int(ura, 10, 13)
}

pub fn estimate_scenario_bonus_skill_pts(
    deck: Option<&SupportDeckPlan>,
    scen: Option<&MasterScenario>,
    wit: i32,
) -> (f64, f64) {
    let sid = scen.map(|s| s.scenario_id).unwrap_or(5);
    let wit_rate = wit_activation_rate(wit);
    let mut has_30137 = false;
    let mut has_30052 = false;
    let mut total_rb = 0;

    if let Some(dk) = deck {
        for c in &dk.cards {
            total_rb += c.race_bonus;
            if c.support_card_id == 30137 {
                has_30137 = true;
            } else if c.support_card_id == 30052 {
                has_30052 = true;
            }
        }
    }

    if sid == 5 {
        if has_30137 {
            let procs = 0.85 * wit_rate * 2.0;
            return ((1200.0 + 650.0) * 0.85 * wit_rate, procs);
        }
        let procs = 0.82 * wit_rate;
        return (900.0 * procs, procs);
    }
    if sid == 3 {
        if has_30052 {
            let procs = 0.84 * wit_rate + 0.86 * wit_rate;
            return (1200.0 * 0.84 * wit_rate + 500.0 * 0.86 * wit_rate, procs);
        }
        let procs = 0.80 * wit_rate;
        return (900.0 * procs, procs);
    }
    if sid == 4 {
        let procs = 0.80 * wit_rate;
        let base = if total_rb >= 50 { 600.0 } else { 450.0 };
        return (base * procs, procs);
    }
    if sid == 2 {
        let procs = 0.82 * wit_rate;
        return (500.0 * procs, procs);
    }
    (0.0, 0.0)
}

#[allow(clippy::too_many_arguments)]
pub fn compute_runner_score(
    cat_index: usize,
    _style_id: i32,
    surf_apt: i32,
    dist_apt: i32,
    st_apt: i32,
    spd: i32,
    sta: i32,
    pow: i32,
    gut: i32,
    wit: i32,
    evaluated_skills: &[SkillEvaluation],
    has_concentration: bool,
    has_style_clash: bool,
    is_ace: bool,
    team_multiplier: f64,
    extra_scenario_skill_pts: f64,
    extra_scenario_procs: f64,
) -> TtScoreBreakdown {
    let mut bd = TtScoreBreakdown {
        has_style_clash,
        projected_wit_proc_pct: (wit_activation_rate(wit) * 100.0).round() as i32,
        ..Default::default()
    };

    let mut skill_pts = extra_scenario_skill_pts;
    let mut expected_procs = extra_scenario_procs;
    let mut race_perf = 0.0;
    let mut rec_reduction = 0.0;
    let mut evo_count = 0;

    for se in evaluated_skills {
        if !se.is_compatible {
            continue;
        }
        skill_pts += se.base_trigger_pts * se.effective_proc_prob;
        expected_procs += se.effective_proc_prob;
        race_perf += se.race_perf_bonus * se.effective_proc_prob;
        if se.is_evolved_pink {
            evo_count += 1;
        }
        if se.is_recovery {
            rec_reduction += (if se.is_gold_or_evolved { 175.0 } else { 65.0 }) * se.effective_proc_prob;
        }
    }
    bd.skill_activation_pts = skill_pts.round();
    bd.expected_skill_procs = (expected_procs * 10.0).round() / 10.0;
    bd.evolved_skill_count = evo_count;

    let req_sta = match cat_index {
        3 => 1240.0,
        2 => 960.0,
        0 => 480.0,
        _ => 600.0,
    };
    let effective_req_sta = (req_sta - rec_reduction).max(360.0);
    let mut sta_ratio = ((sta as f64) / effective_req_sta).clamp(0.42, 1.04);
    if sta_ratio < 1.0 {
        sta_ratio = sta_ratio.powf(1.55);
    }

    let surf_mult = if surf_apt >= 7 { 1.0 } else if surf_apt == 6 { 0.84 } else if surf_apt == 5 { 0.70 } else { 0.55 };
    let dist_mult = if dist_apt >= 8 { 1.07 } else if dist_apt == 7 { 1.0 } else if dist_apt == 6 { 0.85 } else { 0.72 };
    let style_mult = if st_apt >= 7 { 1.0 } else if st_apt == 6 { 0.90 } else { 0.78 };

    let (spd_w, pow_w, gut_w) = match cat_index {
        0 => (1.26, 0.68, 0.24),
        4 => (1.14, 0.92, 0.32),
        2 => (1.15, 0.84, 0.36),
        3 => (1.12, 0.86, 0.42),
        _ => (1.20, 0.76, 0.30),
    };

    let raw_strength = ((spd as f64) * spd_w * dist_mult * surf_mult
        + (pow as f64) * pow_w * surf_mult
        + (wit as f64) * 0.48 * style_mult
        + (gut as f64) * gut_w)
        * sta_ratio
        + race_perf * 0.32;

    let norm = ((raw_strength - 1500.0) / 3050.0).clamp(0.0, 1.0);
    let placement_pts = 2200.0 + norm.powf(1.12) * 7600.0;
    bd.placement_pts = placement_pts.round();

    let mut good_pos = 1050.0 + (((wit as f64) * 0.35 + (spd as f64) * 0.25) * style_mult).min(850.0);
    if has_style_clash {
        good_pos = (good_pos - 750.0).max(300.0);
    }
    bd.good_positioning_pts = good_pos.round();

    let std_time = (2000.0 * norm.powf(0.95) * if dist_apt >= 8 { 1.08 } else { 1.0 }).clamp(150.0, 2000.0);
    let start_calm = (420.0 + ((wit as f64) / 1200.0) * 680.0 + if has_concentration { 380.0 } else { 0.0 }).min(1500.0);
    bd.start_and_time_pts = (std_time + start_calm).round();

    let base_total = bd.placement_pts + bd.skill_activation_pts + bd.good_positioning_pts + bd.start_and_time_pts;
    bd.base_total_pts = base_total.round();
    bd.ace_bonus_pts = if is_ace { (base_total * 0.10).round() } else { 0.0 };
    bd.multiplied_total_pts = ((base_total + bd.ace_bonus_pts) * team_multiplier).round();
    bd
}

fn add_blue_tag_bonuses(tags: &[String], spd: &mut f64, sta: &mut f64, pow: &mut f64, gut: &mut f64, wit: &mut f64) {
    for t in tags {
        let Some(idx) = t.find('★') else { continue };
        let prefix = &t[..idx];
        let Some(sp) = prefix.rfind(' ') else { continue };
        let Ok(stars) = prefix[sp + 1..].parse::<i32>() else { continue };
        let val = (stars as f64) * 12.0;
        let low = t.to_lowercase();
        if low.starts_with("speed") {
            *spd += val;
        } else if low.starts_with("stamina") {
            *sta += val;
        } else if low.starts_with("power") {
            *pow += val;
        } else if low.starts_with("guts") {
            *gut += val;
        } else if low.starts_with("wit") {
            *wit += val;
        }
    }
}

fn clamp_int(v: f64, min: i32, max: i32) -> i32 {
    (v.round() as i32).clamp(min, max)
}
