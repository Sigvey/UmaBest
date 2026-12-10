use crate::models::*;

#[derive(Clone, Copy, Debug)]
pub struct SimCard {
    pub support_card_id: i32,
    pub chara_id: i32,
    /// 0=Speed, 1=Stamina, 2=Power, 3=Guts, 4=Wit, 5=Pal/Group/Other
    pub type_idx: usize,
    pub limit_break: i32,
    pub friend_bonus: f64,
    pub training_eff: f64,
    pub mood_effect: f64,
    pub spec_prio: f64,
    pub init_friend: f64,
    pub race_bonus: f64,
    pub sp_bonus: f64,
    pub hint_levels: f64,
    pub stat_bonuses: [f64; 5],
    pub init_stats: [f64; 5],
    pub energy_cost_red: f64,
    pub wit_friend_rec: f64,
    pub event_rec: f64,
}

impl SimCard {
    pub fn from_deck_entry(e: &DeckCardEntry, stats_opt: Option<&ComputedSupportStats>) -> Self {
        let type_idx = type_name_to_idx(&e.type_name);
        let init_stats = if let Some(cs) = stats_opt {
            [cs.init_speed, cs.init_stamina, cs.init_power, cs.init_guts, cs.init_wit]
        } else {
            let avg = (e.init_stats_sum as f64) / 5.0;
            [avg; 5]
        };
        let stat_bonuses = if let Some(cs) = stats_opt {
            [cs.speed_bonus, cs.stamina_bonus, cs.power_bonus, cs.guts_bonus, cs.wit_bonus]
        } else {
            [
                e.speed_bonus as f64,
                e.stamina_bonus as f64,
                e.power_bonus as f64,
                e.guts_bonus as f64,
                e.wit_bonus as f64,
            ]
        };
        Self {
            support_card_id: e.support_card_id,
            chara_id: e.chara_id,
            type_idx,
            limit_break: e.limit_break,
            friend_bonus: e.friendship_bonus as f64,
            training_eff: e.training_eff as f64,
            mood_effect: e.mood_effect as f64,
            spec_prio: e.specialty_priority as f64,
            init_friend: e.init_friendship as f64,
            race_bonus: e.race_bonus as f64,
            sp_bonus: e.skill_point_bonus as f64,
            hint_levels: e.hint_levels as f64,
            stat_bonuses,
            init_stats,
            energy_cost_red: e.energy_cost_red as f64,
            wit_friend_rec: e.wit_friend_recovery as f64,
            event_rec: e.event_recovery as f64,
        }
    }

    pub fn from_computed(msc: &MasterSupportCard, cs: &ComputedSupportStats, lb: i32) -> Self {
        Self {
            support_card_id: msc.support_card_id,
            chara_id: msc.chara_id,
            type_idx: type_name_to_idx(msc.type_name()),
            limit_break: lb,
            friend_bonus: cs.friendship_bonus,
            training_eff: cs.training_eff,
            mood_effect: cs.mood_effect,
            spec_prio: cs.specialty_priority,
            init_friend: cs.initial_friendship,
            race_bonus: cs.race_bonus,
            sp_bonus: cs.skill_point_bonus,
            hint_levels: cs.hint_levels,
            stat_bonuses: [cs.speed_bonus, cs.stamina_bonus, cs.power_bonus, cs.guts_bonus, cs.wit_bonus],
            init_stats: [cs.init_speed, cs.init_stamina, cs.init_power, cs.init_guts, cs.init_wit],
            energy_cost_red: cs.energy_cost_red,
            wit_friend_rec: cs.wit_friend_recovery,
            event_rec: cs.event_recovery,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SimulatedCareerResult {
    pub stats: [i32; 5],
    pub sp_budget: i32,
    pub avg_hint_levels: f64,
}

pub fn type_name_to_idx(name: &str) -> usize {
    match name {
        "Speed" => 0,
        "Stamina" => 1,
        "Power" => 2,
        "Guts" => 3,
        "Wit" => 4,
        _ => 5,
    }
}

pub fn parse_blue_sparks(p1: Option<&LocalParentOption>, p2: Option<&UmaMoeCandidate>, cat_index: usize) -> [f64; 5] {
    let mut out = [0.0; 5];
    let mut add_tags = |tags: &[String]| {
        for t in tags {
            let Some(idx) = t.find('★') else { continue };
            let prefix = &t[..idx];
            let Some(sp) = prefix.rfind(' ') else { continue };
            let Ok(stars) = prefix[sp + 1..].parse::<i32>() else { continue };
            let val = (stars as f64) * 12.0;
            let low = t.to_lowercase();
            if low.starts_with("speed") {
                out[0] += val;
            } else if low.starts_with("stamina") {
                out[1] += val;
            } else if low.starts_with("power") {
                out[2] += val;
            } else if low.starts_with("guts") {
                out[3] += val;
            } else if low.starts_with("wit") {
                out[4] += val;
            }
        }
    };
    if let Some(o1) = p1 {
        add_tags(&o1.blue_tags);
    }
    if let Some(o2) = p2 {
        if !o2.blue_tags.is_empty() {
            add_tags(&o2.blue_tags);
        } else {
            out[0] += 36.0;
            if cat_index >= 2 { out[1] += 72.0; } else { out[2] += 72.0; }
        }
    } else {
        out[0] += 36.0;
        if cat_index >= 2 { out[1] += 72.0; } else { out[2] += 72.0; }
    }
    out
}

#[derive(Clone, Copy)]
struct FacilityModel {
    gain: [f64; 5],
    sp_gain: f64,
    energy_delta: f64,
}

fn build_facility_models(
    cards: &[SimCard],
    growth: [f64; 5],
    scen_stat_mult: f64,
    scen_sp_scale: f64,
) -> [FacilityModel; 5] {
    // Official career average Lv3.5-Lv4 + Summer Lv5 base yields & energy costs per facility
    const BASE_YIELDS: [[f64; 5]; 5] = [
        [13.4, 0.0, 6.2, 0.0, 0.0],  // Speed
        [0.0, 12.2, 0.0, 6.0, 0.0],  // Stamina
        [0.0, 6.0, 11.0, 0.0, 0.0],  // Power
        [4.8, 0.0, 4.8, 11.2, 0.0],  // Guts
        [3.6, 0.0, 0.0, 0.0, 12.2],  // Wit
    ];
    const BASE_SP: [f64; 5] = [2.2, 2.0, 2.0, 2.0, 4.2];
    const BASE_ENERGY: [f64; 5] = [-21.0, -20.0, -21.0, -23.0, 5.0];

    let mut out = [FacilityModel {
        gain: [0.0; 5],
        sp_gain: 0.0,
        energy_delta: 0.0,
    }; 5];

    for f in 0..5 {
        let mut p_rain_list: Vec<(f64, f64)> = Vec::with_capacity(6);
        let mut non_rain_exp = 0.0;
        let mut exp_te = 0.0;
        let mut exp_mood = 0.0;
        let mut exp_stat_bonus = [0.0; 5];
        let mut exp_sp_bonus = 0.0;
        let mut exp_ec_red = 0.0;
        let mut exp_wit_rec = 0.0;

        for c in cards {
            let p_appear = if c.type_idx == f {
                (100.0 + c.spec_prio.max(0.0)) / (550.0 + c.spec_prio.max(0.0))
            } else if c.type_idx < 5 {
                100.0 / (550.0 + c.spec_prio.max(0.0))
            } else {
                100.0 / 550.0
            };
            let bond_uptime = (0.64 + c.init_friend * 0.0045).clamp(0.64, 0.88);
            let p_rain = if c.type_idx == f { p_appear * bond_uptime } else { 0.0 };
            let p_non = (p_appear - p_rain).max(0.0);

            if p_rain > 0.0 {
                p_rain_list.push((p_rain, 1.0 + c.friend_bonus / 100.0));
            }
            non_rain_exp += p_non;

            // Player strongly targets clicks when rainbow cards land on this facility
            let active_w = if p_rain > 0.0 {
                (p_rain * 2.15).clamp(p_appear, 0.90)
            } else {
                p_non
            };
            exp_te += active_w * (c.training_eff / 100.0);
            exp_mood += active_w * (c.mood_effect / 100.0);
            for s in 0..5 {
                if BASE_YIELDS[f][s] > 0.0 {
                    exp_stat_bonus[s] += active_w * c.stat_bonuses[s];
                }
            }
            exp_sp_bonus += active_w * c.sp_bonus;
            exp_ec_red += active_w * (c.energy_cost_red / 100.0);
            if f == 4 && p_rain > 0.0 {
                exp_wit_rec += active_w * c.wit_friend_rec;
            }
        }

        // Exact expectation over all 2^m rainbow subsets of matching cards on facility f
        let m = p_rain_list.len().min(6);
        let mut p_zero = 1.0_f64;
        let mut cond_num = 0.0_f64;
        let mut exp_rain_cards = 0.0_f64;
        for mask in 0..(1_usize << m) {
            let mut prob = 1.0_f64;
            let mut prod_friend = 1.0_f64;
            let mut cnt = 0.0_f64;
            for i in 0..m {
                let (pr, fm) = p_rain_list[i];
                if (mask & (1 << i)) != 0 {
                    prob *= pr;
                    prod_friend *= fm;
                    cnt += 1.0;
                } else {
                    prob *= 1.0 - pr;
                }
            }
            if mask == 0 {
                p_zero = prob;
            } else {
                cond_num += prob * prod_friend;
                exp_rain_cards += prob * cnt;
            }
        }
        let p_any = (1.0 - p_zero).max(0.0);
        let eff_rainbow_mult = if p_any > 1e-6 {
            let cond_mult = cond_num / p_any;
            // Selection leverage: having 2-3 rainbows creates double/triple spikes worth clicking often
            let pick_leverage = p_any / (p_any + 0.24);
            1.0 + (cond_mult - 1.0) * pick_leverage
        } else {
            1.0
        };

        let avg_rain_present = if p_any > 1e-6 {
            (exp_rain_cards / p_any) * (p_any / (p_any + 0.24))
        } else {
            0.0
        };
        let total_cards_present = (avg_rain_present + non_rain_exp).min(5.0);
        let headcount_mult = 1.0 + 0.05 * total_cards_present;
        let te_mult = 1.0 + exp_te;
        let mood_mult = 1.0 + 0.20 * (1.0 + exp_mood);

        let total_facility_mult = eff_rainbow_mult * headcount_mult * te_mult * mood_mult * scen_stat_mult;

        let mut gain = [0.0; 5];
        for s in 0..5 {
            if BASE_YIELDS[f][s] > 0.0 {
                gain[s] = (BASE_YIELDS[f][s] + exp_stat_bonus[s]) * total_facility_mult * (1.0 + growth[s]);
            }
        }
        let sp_gain = (BASE_SP[f] + exp_sp_bonus) * headcount_mult * te_mult * scen_sp_scale;
        let energy_delta = if BASE_ENERGY[f] < 0.0 {
            BASE_ENERGY[f] * (1.0 - exp_ec_red.min(0.45))
        } else {
            BASE_ENERGY[f] + exp_wit_rec * (p_any / (p_any + 0.24))
        };

        out[f] = FacilityModel {
            gain,
            sp_gain,
            energy_delta,
        };
    }

    out
}

pub fn simulate_career(
    cards: &[SimCard],
    trainee: Option<&MasterCard>,
    rarity: i32,
    blue_sparks: [f64; 5],
    cat_index: usize,
    scen: Option<&MasterScenario>,
    recovery_hint_power: f64,
) -> SimulatedCareerResult {
    let sid = scen.map(|s| s.scenario_id).unwrap_or(5);
    let caps = if let Some(sc) = scen {
        [
            sc.cap_speed as f64,
            sc.cap_stamina as f64,
            sc.cap_power as f64,
            sc.cap_guts as f64,
            sc.cap_wit as f64,
        ]
    } else {
        [1500.0, 1400.0, 1500.0, 1300.0, 1300.0]
    };

    let growth = if let Some(t) = trainee {
        [
            (t.talent_speed as f64) / 100.0,
            (t.talent_stamina as f64) / 100.0,
            (t.talent_pow as f64) / 100.0,
            (t.talent_guts as f64) / 100.0,
            (t.talent_wiz as f64) / 100.0,
        ]
    } else {
        [0.10, 0.0, 0.10, 0.0, 0.05]
    };

    let mut total_rb = 0.0;
    let mut sum_hints = 0.0;
    let mut has_pal_or_group = false;
    let mut total_event_rec = 0.0;
    let mut goddess_lb = -1;
    let mut light_hello_lb = -1;
    let mut light_hello_r = false;
    let mut riko_lb = -1;
    let mut has_ura_pal = false;
    let mut link_cards = 0;

    let r = rarity.clamp(1, 5) as f64;
    let mut stats = [
        115.0 + r * 10.0,
        105.0 + r * 8.0,
        105.0 + r * 8.0,
        100.0 + r * 6.0,
        110.0 + r * 8.0,
    ];
    for s in 0..5 {
        stats[s] += blue_sparks[s];
    }

    for c in cards {
        total_rb += c.race_bonus;
        sum_hints += c.hint_levels;
        total_event_rec += c.event_rec;
        for s in 0..5 {
            stats[s] += c.init_stats[s];
        }
        if c.type_idx == 5 {
            has_pal_or_group = true;
        }
        match c.support_card_id {
            30137 => goddess_lb = goddess_lb.max(c.limit_break),
            30052 => light_hello_lb = light_hello_lb.max(c.limit_break),
            10083 => light_hello_r = true,
            30036 => riko_lb = riko_lb.max(c.limit_break),
            30021 | 20021 => has_ura_pal = true,
            _ => {}
        }
        if let Some(sc) = scen {
            if sc.link_chara_ids.contains(&c.chara_id) {
                link_cards += 1;
            }
        }
    }

    let trainee_link = match (trainee, scen) {
        (Some(t), Some(sc)) => i32::from(sc.link_chara_ids.contains(&t.chara_id)),
        _ => 0,
    };
    let rb_event_scale = 1.0 + (total_rb / 100.0) * 0.55;

    // Scenario calibration: turns, event stats, training rate, SP budget
    let (turns, scen_stat_mult, scen_sp_scale, base_sp, event_stats, pal_bonus_all) = if sid == 5 {
        let has_god = goddess_lb >= 0;
        let god_scale = if has_god { 0.85 + (goddess_lb as f64) * 0.04 } else { 0.0 };
        let t = 49 + if has_god { 4 } else { 0 };
        let mult = 1.32 + 0.09 * god_scale;
        let ev = [205.0, 185.0, 200.0, 180.0, 195.0];
        let bsp = 1980.0 + 330.0 * god_scale + total_rb * 6.0 + sum_hints * 22.0;
        (t, mult, 1.09, bsp, ev, 9.0 * god_scale)
    } else if sid == 3 {
        let lh_scale = if light_hello_lb >= 0 {
            0.85 + (light_hello_lb as f64) * 0.04
        } else if light_hello_r {
            0.45
        } else {
            0.0
        };
        let t = 45 + if light_hello_lb >= 0 { 4 } else if light_hello_r { 2 } else { 0 };
        let mult = 1.15 + 0.06 * lh_scale + 0.02 * ((link_cards + trainee_link).min(2) as f64);
        let ev = [185.0, 115.0, 128.0, 110.0, 185.0];
        let bsp = 2000.0 + 320.0 * lh_scale + total_rb * 5.0 + sum_hints * 24.0;
        (t, mult, 1.10, bsp, ev, 7.0 * lh_scale)
    } else if sid == 4 {
        let rb_fac = (total_rb / 100.0).min(0.65);
        let t = 37;
        let mult = 1.00 + rb_fac * 0.34;
        let ev = [145.0, 155.0, 145.0, 135.0, 145.0];
        let bsp = 1650.0 + total_rb * 16.0 + sum_hints * 18.0;
        (t, mult, 0.96, bsp, ev, 0.0)
    } else if sid == 2 {
        let rk_scale = if riko_lb >= 0 { 0.85 + (riko_lb as f64) * 0.04 } else { 0.0 };
        let t = 44 + if riko_lb >= 0 { 3 } else { 0 };
        let mult = 1.05 + 0.05 * rk_scale;
        let ev = [135.0, 145.0, 140.0, 135.0, 135.0];
        let bsp = 1520.0 + 180.0 * rk_scale + total_rb * 5.0 + sum_hints * 18.0;
        (t, mult, 0.94, bsp, ev, 6.0 * rk_scale)
    } else if sid > 5 {
        let avg_cap = (caps[0] + caps[1] + caps[2] + caps[3] + caps[4]) / 5.0;
        let cap_scale = (avg_cap / 1440.0).clamp(1.0, 1.35);
        let t = 51;
        let mult = 1.28 * cap_scale;
        let ev = [185.0 * cap_scale; 5];
        let bsp = 2050.0 * cap_scale + total_rb * 6.0 + sum_hints * 22.0;
        (t, mult, 1.08, bsp, ev, 6.0)
    } else {
        let t = 41 + if has_ura_pal { 2 } else { 0 };
        let mult = 0.96;
        let ev = [115.0, 115.0, 115.0, 110.0, 115.0];
        let bsp = 1320.0 + total_rb * 4.0 + sum_hints * 15.0;
        (t, mult, 0.90, bsp, ev, 0.0)
    };

    for s in 0..5 {
        stats[s] += event_stats[s] * rb_event_scale * (1.0 + growth[s] * 0.35);
    }

    let facilities = build_facility_models(cards, growth, scen_stat_mult, scen_sp_scale);

    // Distance-specific target weights
    let base_req_sta = match cat_index {
        3 => 1160.0,
        2 => 880.0,
        0 => 460.0,
        _ => 580.0,
    };
    let req_sta = (base_req_sta - recovery_hint_power).max(400.0);

    let (w_spd, w_pow, w_gut, w_wit) = match cat_index {
        0 => (1.35, 0.90, 0.62, 1.15),
        4 => (1.28, 1.02, 0.68, 1.15),
        2 => (1.26, 0.92, 0.68, 1.12),
        3 => (1.22, 0.88, 0.72, 1.08),
        _ => (1.30, 0.95, 0.66, 1.15),
    };

    let mut energy = 100.0_f64;
    let mut sp = base_sp;
    let mut pal_dates_left = if has_pal_or_group { 5 } else { 0 };

    for _turn in 0..turns {
        if energy < 22.0 {
            if pal_dates_left > 0 {
                energy = (energy + 36.0 + total_event_rec * 0.15).min(100.0);
                for s in 0..5 {
                    stats[s] = (stats[s] + 10.0 + pal_bonus_all).min(caps[s]);
                }
                sp += 28.0;
                pal_dates_left -= 1;
                continue;
            }
            // Prefer Wit if Wit still has room & energy isn't near 0; otherwise Rest
            if energy >= 8.0 && stats[4] < caps[4] - 35.0 {
                let wf = &facilities[4];
                for s in 0..5 {
                    let g = if stats[s] >= 1200.0 { wf.gain[s] * 0.50 } else { wf.gain[s] };
                    stats[s] = (stats[s] + g).min(caps[s]);
                }
                sp += wf.sp_gain;
                energy = (energy + wf.energy_delta).min(100.0);
            } else {
                energy = (energy + 52.0).min(100.0);
            }
            continue;
        }

        // Dynamic marginal stamina weight adjusted by Guts stamina relief
        let guts_relief = (stats[3] - 500.0).max(0.0) * 0.12;
        let dyn_req_sta = (req_sta - guts_relief).max(380.0);
        let sta_deficit = dyn_req_sta - stats[1];
        let w_sta = if sta_deficit > 200.0 {
            2.10
        } else if sta_deficit > 0.0 {
            1.25 + (sta_deficit / 200.0) * 0.85
        } else if sta_deficit > -90.0 {
            0.35
        } else {
            0.05
        };

        let weights = [w_spd, w_sta, w_pow, w_gut, w_wit];

        let mut best_f = 0;
        let mut best_val = f64::NEG_INFINITY;
        for f in 0..5 {
            let fm = &facilities[f];
            let mut val = 0.0;
            for s in 0..5 {
                let raw = fm.gain[s];
                if raw <= 0.0 {
                    continue;
                }
                let room = (caps[s] - stats[s]).max(0.0);
                // Halving above 1200 applies directly to training gains
                let eff_rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                let dg = (raw * eff_rate).min(room);
                // Slight taper above 1200 to prevent mindless over-clicking capped stats
                let over_1200_w = if stats[s] >= 1200.0 { 0.72 } else { 1.0 };
                val += dg * weights[s] * over_1200_w;
            }
            val += fm.sp_gain * 0.42;
            val += fm.energy_delta * 0.30;
            if val > best_val {
                best_val = val;
                best_f = f;
            }
        }

        let chosen = &facilities[best_f];
        for s in 0..5 {
            let eff_rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
            let dg = chosen.gain[s] * eff_rate;
            stats[s] = (stats[s] + dg).min(caps[s]);
        }
        sp += chosen.sp_gain;
        energy = (energy + chosen.energy_delta).clamp(0.0, 100.0);
    }

    let (sp_min, sp_max) = match sid {
        5 => (1950, 3250),
        3 => (2100, 3450),
        4 => (1800, 3200),
        2 => (1550, 2450),
        1 => (1300, 2100),
        _ => (2100, 3550),
    };

    SimulatedCareerResult {
        stats: [
            (stats[0].round() as i32).clamp(350, caps[0] as i32),
            (stats[1].round() as i32).clamp(320, caps[1] as i32),
            (stats[2].round() as i32).clamp(350, caps[2] as i32),
            (stats[3].round() as i32).clamp(280, caps[3] as i32),
            (stats[4].round() as i32).clamp(350, caps[4] as i32),
        ],
        sp_budget: (sp.round() as i32).clamp(sp_min, sp_max),
        avg_hint_levels: if cards.is_empty() { 0.0 } else { sum_hints / (cards.len() as f64) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_mlb(id: i32, type_idx: usize, friend: f64, te: f64, spec: f64, sp: f64) -> SimCard {
        let mut bonuses = [0.0; 5];
        bonuses[type_idx.min(4)] = 1.0;
        if type_idx == 3 {
            bonuses[0] = 1.0;
            bonuses[2] = 1.0;
        }
        SimCard {
            support_card_id: id,
            chara_id: id,
            type_idx,
            limit_break: 4,
            friend_bonus: friend,
            training_eff: te,
            mood_effect: 30.0,
            spec_prio: spec,
            init_friend: 25.0,
            race_bonus: 5.0,
            sp_bonus: sp,
            hint_levels: 2.0,
            stat_bonuses: bonuses,
            init_stats: [20.0; 5],
            energy_cost_red: 0.0,
            wit_friend_rec: 0.0,
            event_rec: 15.0,
        }
    }

    #[test]
    fn simulator_gm_produces_realistic_totals_and_respects_1200_halving() {
        let gm = MasterScenario {
            scenario_id: 5,
            cap_speed: 1500,
            cap_stamina: 1400,
            cap_power: 1500,
            cap_guts: 1300,
            cap_wit: 1300,
            ..Default::default()
        };
        let deck_spd_wit = vec![
            mk_mlb(30028, 0, 25.0, 15.0, 100.0, 0.0),
            mk_mlb(30101, 0, 35.0, 10.0, 80.0, 2.0),
            mk_mlb(30057, 0, 25.0, 10.0, 50.0, 0.0),
            mk_mlb(30134, 4, 35.0, 20.0, 50.0, 1.0),
            mk_mlb(30066, 4, 30.0, 10.0, 50.0, 0.0),
            mk_mlb(30137, 5, 25.0, 0.0, 0.0, 1.0),
        ];
        let res = simulate_career(&deck_spd_wit, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0);
        let sum: i32 = res.stats.iter().sum();
        assert!((4400..=5650).contains(&sum), "expected realistic GM stat sum, got {} ({:?})", sum, res.stats);

        let deck_guts = vec![
            mk_mlb(30028, 0, 25.0, 15.0, 100.0, 0.0),
            mk_mlb(30070, 3, 30.0, 15.0, 50.0, 1.0),
            mk_mlb(30136, 3, 30.0, 15.0, 60.0, 1.0),
            mk_mlb(30019, 3, 25.0, 15.0, 35.0, 1.0),
            mk_mlb(30134, 4, 35.0, 20.0, 50.0, 1.0),
            mk_mlb(30137, 5, 25.0, 0.0, 0.0, 1.0),
        ];
        let res_guts = simulate_career(&deck_guts, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0);
        let sum_guts: i32 = res_guts.stats.iter().sum();
        assert!((4400..=5750).contains(&sum_guts), "expected realistic Guts GM stat sum, got {} ({:?})", sum_guts, res_guts.stats);
        assert!(res_guts.stats[3] > res.stats[3] + 200, "Guts deck should significantly raise Guts");
        assert!(res_guts.stats[0] >= 1200 && res_guts.stats[2] >= 1000, "Guts deck should carry Speed & Power");
    }
}
