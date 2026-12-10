use crate::models::*;

#[derive(Clone, Copy, Debug, Default)]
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
    #[allow(dead_code)]
    pub hint_freq: f64,
    pub failure_prot: f64,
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
            hint_freq: stats_opt.map(|cs| cs.hint_freq).unwrap_or(0.0),
            failure_prot: stats_opt.map(|cs| cs.failure_protection).unwrap_or(e.failure_protection as f64),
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
            hint_freq: cs.hint_freq,
            failure_prot: cs.failure_protection,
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
    #[allow(dead_code)]
    pub stats_p50: [i32; 5],
    #[allow(dead_code)]
    pub stats_p75: [i32; 5],
    pub sp_budget: i32,
    #[allow(dead_code)]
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
struct Rng64(u64);

impl Rng64 {
    #[inline]
    fn from_seed(cat_index: usize, sid: i32, rollout: usize) -> Self {
        let mut x = 0x9E37_79B9_7F4A_7C15_u64
            ^ ((cat_index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
            ^ (((sid as u64).wrapping_add(1)).wrapping_mul(0x94D0_49BB_1331_11EB))
            ^ ((rollout as u64).wrapping_add(1)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        if x == 0 {
            x = 0x1234_5678_9ABC_DEF0;
        }
        Self(x)
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[inline]
    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / 9007199254740992.0)
    }
}

// Official facility Lv1..Lv5 base stat yields: LEVEL_YIELDS[facility][lv_0..4][stat]
const LEVEL_YIELDS: [[[f64; 5]; 5]; 5] = [
    // Speed (0)
    [
        [10.0, 0.0, 5.0, 0.0, 0.0],
        [11.0, 0.0, 5.0, 0.0, 0.0],
        [12.0, 0.0, 5.0, 0.0, 0.0],
        [13.0, 0.0, 6.0, 0.0, 0.0],
        [14.0, 0.0, 7.0, 0.0, 0.0],
    ],
    // Stamina (1)
    [
        [0.0, 9.0, 0.0, 4.0, 0.0],
        [0.0, 10.0, 0.0, 4.0, 0.0],
        [0.0, 11.0, 0.0, 5.0, 0.0],
        [0.0, 12.0, 0.0, 5.0, 0.0],
        [0.0, 13.0, 0.0, 6.0, 0.0],
    ],
    // Power (2)
    [
        [0.0, 5.0, 8.0, 0.0, 0.0],
        [0.0, 5.0, 9.0, 0.0, 0.0],
        [0.0, 5.0, 10.0, 0.0, 0.0],
        [0.0, 6.0, 11.0, 0.0, 0.0],
        [0.0, 7.0, 12.0, 0.0, 0.0],
    ],
    // Guts (3)
    [
        [4.0, 0.0, 4.0, 8.0, 0.0],
        [4.0, 0.0, 4.0, 9.0, 0.0],
        [4.0, 0.0, 4.0, 10.0, 0.0],
        [5.0, 0.0, 5.0, 11.0, 0.0],
        [5.0, 0.0, 5.0, 12.0, 0.0],
    ],
    // Wit (4)
    [
        [2.0, 0.0, 0.0, 0.0, 9.0],
        [3.0, 0.0, 0.0, 0.0, 10.0],
        [3.0, 0.0, 0.0, 0.0, 11.0],
        [4.0, 0.0, 0.0, 0.0, 12.0],
        [4.0, 0.0, 0.0, 0.0, 13.0],
    ],
];

const LEVEL_ENERGY: [[f64; 5]; 5] = [
    [-21.0, -22.0, -23.0, -24.0, -25.0], // Speed
    [-19.0, -20.0, -21.0, -22.0, -23.0], // Stamina
    [-20.0, -21.0, -22.0, -23.0, -24.0], // Power
    [-22.0, -23.0, -24.0, -25.0, -26.0], // Guts
    [5.0, 5.0, 5.0, 5.0, 5.0],           // Wit
];

const BASE_SP_FAC: [f64; 5] = [2.0, 2.0, 2.0, 2.0, 4.5];

#[allow(dead_code)]
pub fn simulate_career(
    cards: &[SimCard],
    trainee: Option<&MasterCard>,
    rarity: i32,
    blue_sparks: [f64; 5],
    cat_index: usize,
    scen: Option<&MasterScenario>,
    recovery_hint_power: f64,
) -> SimulatedCareerResult {
    simulate_career_mc(cards, trainee, rarity, blue_sparks, cat_index, scen, recovery_hint_power, None, 130, 32)
}

#[derive(Clone, Copy, Default)]
struct RolloutOutcome {
    stats: [f64; 5],
    sp: f64,
    quality: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn simulate_career_mc(
    cards: &[SimCard],
    trainee: Option<&MasterCard>,
    rarity: i32,
    blue_sparks: [f64; 5],
    cat_index: usize,
    scen: Option<&MasterScenario>,
    recovery_hint_power: f64,
    target_sta_override: Option<f64>,
    affinity_score: i32,
    rollouts: usize,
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

    let n_cards = cards.len().min(6);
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
    let mut base_start_stats = [
        115.0 + r * 10.0,
        105.0 + r * 8.0,
        105.0 + r * 8.0,
        100.0 + r * 6.0,
        110.0 + r * 8.0,
    ];
    // Turn-0 inheritance grants ~58% of blue sparks upfront; the remainder depends on April Year 2 & 3 Inspirations
    for s in 0..5 {
        base_start_stats[s] += blue_sparks[s] * 0.58;
    }

    let mut card_init_bond = [0.0_f64; 6];
    let mut card_total_w = [550.0_f64; 6];
    for i in 0..n_cards {
        let c = &cards[i];
        total_rb += c.race_bonus;
        sum_hints += c.hint_levels;
        total_event_rec += c.event_rec;
        for s in 0..5 {
            base_start_stats[s] += c.init_stats[s];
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
        card_init_bond[i] = c.init_friend.clamp(0.0, 100.0);
        card_total_w[i] = 550.0 + if c.type_idx < 5 { c.spec_prio.max(0.0) } else { 0.0 };
    }

    let trainee_link = match (trainee, scen) {
        (Some(t), Some(sc)) => i32::from(sc.link_chara_ids.contains(&t.chara_id)),
        _ => 0,
    };
    let rb_event_scale = 1.0 + (total_rb / 100.0) * 0.55;

    let (turns, scen_stat_mult, scen_sp_scale, base_sp, event_stats, pal_bonus_all, goddess_interval, concert_ramp, unity_burst_stats) =
        if sid == 5 {
            let has_god = goddess_lb >= 0;
            let god_scale = if has_god { 0.85 + (goddess_lb as f64) * 0.04 } else { 0.0 };
            let t = 51 + if has_god { 4 } else { 0 };
            let mult = 1.19 + 0.08 * god_scale;
            let ev = [225.0, 200.0, 220.0, 195.0, 215.0];
            let bsp = 1680.0 + 240.0 * god_scale + total_rb * 6.0 + sum_hints * 22.0;
            let g_int = if has_god { 6 } else { 8 };
            (t, mult, 1.08, bsp, ev, 9.0 * god_scale, g_int, 0.0, 0.0)
        } else if sid == 3 {
            let lh_scale = if light_hello_lb >= 0 {
                0.85 + (light_hello_lb as f64) * 0.04
            } else if light_hello_r {
                0.45
            } else {
                0.0
            };
            let t = 45 + if light_hello_lb >= 0 { 4 } else if light_hello_r { 2 } else { 0 };
            let mult = 1.00 + 0.05 * lh_scale + 0.02 * ((link_cards + trainee_link).min(2) as f64);
            let ev = [180.0, 115.0, 125.0, 110.0, 180.0];
            let bsp = 1780.0 + 260.0 * lh_scale + total_rb * 5.0 + sum_hints * 24.0;
            (t, mult, 1.08, bsp, ev, 7.0 * lh_scale, 0, 0.16 + 0.06 * lh_scale, 0.0)
        } else if sid == 4 {
            let rb_fac = (total_rb / 100.0).min(0.65);
            let t = 37;
            let mult = 0.96 + rb_fac * 0.30;
            let ev = [150.0, 160.0, 150.0, 140.0, 150.0];
            let bsp = 1650.0 + total_rb * 16.0 + sum_hints * 18.0;
            (t, mult, 0.96, bsp, ev, 0.0, 0, 0.0, 0.0)
        } else if sid == 2 {
            let rk_scale = if riko_lb >= 0 { 0.85 + (riko_lb as f64) * 0.04 } else { 0.0 };
            let t = 44 + if riko_lb >= 0 { 3 } else { 0 };
            let mult = 0.94 + 0.04 * rk_scale;
            let ev = [135.0, 145.0, 140.0, 135.0, 135.0];
            let bsp = 1520.0 + 180.0 * rk_scale + total_rb * 5.0 + sum_hints * 18.0;
            (t, mult, 0.94, bsp, ev, 6.0 * rk_scale, 0, 0.0, 22.0 + 6.0 * rk_scale)
        } else if sid > 5 {
            let avg_cap = (caps[0] + caps[1] + caps[2] + caps[3] + caps[4]) / 5.0;
            let cap_scale = (avg_cap / 1440.0).clamp(1.0, 1.35);
            let t = 51;
            let mult = 1.18 * cap_scale;
            let ev = [185.0 * cap_scale; 5];
            let bsp = 2050.0 * cap_scale + total_rb * 6.0 + sum_hints * 22.0;
            (t, mult, 1.08, bsp, ev, 6.0, 0, 0.0, 0.0)
        } else {
            let t = 41 + if has_ura_pal { 2 } else { 0 };
            let mult = 0.90;
            let ev = [115.0, 115.0, 115.0, 110.0, 115.0];
            let bsp = 1320.0 + total_rb * 4.0 + sum_hints * 15.0;
            (t, mult, 0.90, bsp, ev, 0.0, 0, 0.0, 0.0)
        };

    let mut scaled_event = [0.0_f64; 5];
    for s in 0..5 {
        scaled_event[s] = event_stats[s] * rb_event_scale * (1.0 + growth[s] * 0.35);
    }

    let base_req_sta = match cat_index {
        3 => 1160.0,
        2 => 880.0,
        0 => 460.0,
        _ => 580.0,
    };
    let req_sta = target_sta_override
        .unwrap_or_else(|| (base_req_sta - recovery_hint_power).max(400.0))
        .max(380.0);

    let (w_spd, w_pow, w_gut, w_wit) = match cat_index {
        0 => (1.35, 0.90, 0.62, 1.15),
        4 => (1.28, 1.02, 0.68, 1.15),
        2 => (1.26, 0.92, 0.68, 1.12),
        3 => (1.22, 0.88, 0.72, 1.08),
        _ => (1.30, 0.95, 0.66, 1.15),
    };

    // Career phase schedule
    let junior_end = (turns * 28) / 100;
    let insp1_turn = (turns * 34) / 100;
    let summer1_start = (turns * 52) / 100;
    let insp2_turn = (turns * 68) / 100;
    let summer2_start = (turns * 84) / 100;

    let growth_mult = [
        1.0 + growth[0],
        1.0 + growth[1],
        1.0 + growth[2],
        1.0 + growth[3],
        1.0 + growth[4],
    ];
    let inv_turns = 1.0 / (turns as f64).max(1.0);
    let mut early_stats = base_start_stats;
    for s in 0..5 {
        early_stats[s] = (early_stats[s] + scaled_event[s] * 0.40).min(caps[s]);
    }
    let late_ev_step = [
        scaled_event[0] * 0.60 * inv_turns,
        scaled_event[1] * 0.60 * inv_turns,
        scaled_event[2] * 0.60 * inv_turns,
        scaled_event[3] * 0.60 * inv_turns,
        scaled_event[4] * 0.60 * inv_turns,
    ];

    let aff_mult = (1.0 + (affinity_score.max(0) as f64) / 100.0).clamp(1.0, 3.2);
    let p_blue_insp = (0.26 * aff_mult).clamp(0.18, 0.92);

    const FAC_STATS: [&[usize]; 5] = [&[0, 2], &[1, 3], &[1, 2], &[0, 2, 3], &[0, 4]];

    let n_roll = rollouts.clamp(1, 64);
    let mut outcomes = [RolloutOutcome::default(); 64];

    for r_idx in 0..n_roll {
        let mut rng = Rng64::from_seed(cat_index, sid, r_idx);
        let mut stats = early_stats;

        let mut bond = card_init_bond;
        let mut clicks = [0_u8; 5];
        let mut energy = 100.0_f64;
        let mut sp = base_sp;
        let mut pal_dates_left = if has_pal_or_group { 5 } else { 0 };
        let mut train_count = 0_usize;

        for turn in 0..turns {
            // Classic/Senior Event stats drip (respecting 1200 halving)
            for s in 0..5 {
                let rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                stats[s] = (stats[s] + late_ev_step[s] * rate).min(caps[s]);
            }

            // April Year 2 & Year 3 Inspiration Events
            if turn == insp1_turn || turn == insp2_turn {
                for s in 0..5 {
                    if blue_sparks[s] > 0.0 && rng.next_f64() < p_blue_insp {
                        let rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                        stats[s] = (stats[s] + blue_sparks[s] * 0.27 * rate).min(caps[s]);
                        sp += 12.0;
                    }
                }
            }

            let is_summer = (turn >= summer1_start && turn < summer1_start + 4)
                || (turn >= summer2_start && turn < summer2_start + 4);
            let is_junior = turn < junior_end;

            let mut scen_turn_mult = scen_stat_mult;
            if sid == 3 {
                // Grand Concert song buffs accumulate over the career
                scen_turn_mult *= 1.0 + concert_ramp * (turn as f64 * inv_turns);
            } else if sid == 4 && !is_junior && turn % 9 == 0 {
                // Trackblazer shop items boost key stats periodically
                for s in 0..5 {
                    let rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                    stats[s] = (stats[s] + 8.0 * rate).min(caps[s]);
                }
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

            let bond_incentive = if is_junior { 14.0 } else { 5.0 };

            // Single O(n_cards) pass: roll board placement, trickle bond, and accumulate all 5 facilities
            let mut card_fac = [5_usize; 6];
            let mut prod_rainbow = [1.0_f64; 5];
            let mut cnt_present = [0_i32; 5];
            let mut cnt_unbonded = [0_i32; 5];
            let mut sum_te = [0.0_f64; 5];
            let mut sum_mood = [0.0_f64; 5];
            let mut stat_bonus = [[0.0_f64; 5]; 5];
            let mut sp_bonus = [0.0_f64; 5];
            let mut ec_red = [0.0_f64; 5];
            let mut fail_keep = [1.0_f64; 5];
            let mut wit_rec = 0.0_f64;

            for i in 0..n_cards {
                let c = &cards[i];
                let roll = rng.next_f64() * card_total_w[i];
                let f = if c.type_idx < 5 {
                    let w_spec = 100.0 + c.spec_prio.max(0.0);
                    if roll < w_spec {
                        c.type_idx
                    } else {
                        let idx = ((roll - w_spec) * 0.01) as usize;
                        if idx >= 4 {
                            5
                        } else if idx < c.type_idx {
                            idx
                        } else {
                            idx + 1
                        }
                    }
                } else {
                    let idx = (roll * 0.01) as usize;
                    if idx >= 5 { 5 } else { idx }
                };
                card_fac[i] = f;
                let cur_b = (bond[i] + 0.35).min(100.0);
                bond[i] = cur_b;

                if f < 5 {
                    cnt_present[f] += 1;
                    if cur_b < 80.0 {
                        cnt_unbonded[f] += 1;
                    } else if c.type_idx == f {
                        prod_rainbow[f] *= 1.0 + c.friend_bonus * 0.01;
                        if f == 4 {
                            wit_rec += c.wit_friend_rec;
                        }
                    }
                    sum_te[f] += c.training_eff * 0.01;
                    sum_mood[f] += c.mood_effect * 0.01;
                    for &s in FAC_STATS[f] {
                        stat_bonus[f][s] += c.stat_bonuses[s];
                    }
                    sp_bonus[f] += c.sp_bonus;
                    ec_red[f] += c.energy_cost_red * 0.01;
                    fail_keep[f] *= 1.0 - (c.failure_prot * 0.01).clamp(0.0, 0.85);
                }
            }

            let mut best_f = 0_usize;
            let mut best_ev = f64::NEG_INFINITY;
            let mut best_gain = [0.0_f64; 5];
            let mut best_sp = 0.0_f64;
            let mut best_ed = 0.0_f64;
            let mut best_fail = 0.0_f64;

            for f in 0..5 {
                let lv = if is_summer { 4 } else { (clicks[f] >> 2).min(4) as usize };
                let base_y = LEVEL_YIELDS[f][lv];

                let headcount_mult = 1.0 + 0.05 * (cnt_present[f].min(5) as f64);
                let te_mult = 1.0 + sum_te[f];
                let mood_mult = 1.0 + 0.20 * (1.0 + sum_mood[f]);
                let tot_mult = prod_rainbow[f] * headcount_mult * te_mult * mood_mult * scen_turn_mult;

                let mut gain = [0.0_f64; 5];
                let mut raw_val = 0.0_f64;
                for &s in FAC_STATS[f] {
                    let g = (base_y[s] + stat_bonus[f][s]) * tot_mult * growth_mult[s];
                    gain[s] = g;
                    let room = (caps[s] - stats[s]).max(0.0);
                    let eff_rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                    let dg = (g * eff_rate).min(room);
                    let over_w = if stats[s] >= 1200.0 { 0.72 } else { 1.0 };
                    raw_val += dg * weights[s] * over_w;
                }
                let sp_g = (BASE_SP_FAC[f] + sp_bonus[f]) * headcount_mult * te_mult * scen_sp_scale;
                let base_e = LEVEL_ENERGY[f][lv];
                let e_delta = if base_e < 0.0 {
                    base_e * (1.0 - ec_red[f].min(0.45))
                } else {
                    base_e + wit_rec
                };

                let base_fail = if f == 4 {
                    if energy >= 30.0 {
                        0.0
                    } else {
                        let d = 30.0 - energy;
                        (d * d * 0.0005).clamp(0.0, 0.45)
                    }
                } else if energy >= 50.0 {
                    0.0
                } else {
                    let d = 50.0 - energy;
                    (d * d * 0.00039).clamp(0.0, 0.99)
                };
                let p_fail = (base_fail * fail_keep[f]).clamp(0.0, 0.99);

                let util = raw_val + sp_g * 0.42 + (cnt_unbonded[f] as f64) * bond_incentive + e_delta * 0.28;
                let ev = (1.0 - p_fail) * util - p_fail * 95.0;
                if ev > best_ev {
                    best_ev = ev;
                    best_f = f;
                    best_gain = gain;
                    best_sp = sp_g;
                    best_ed = e_delta;
                    best_fail = p_fail;
                }
            }

            // Decide between Training, Pal/Group Date, or Rest
            let should_date = pal_dates_left > 0
                && energy < 64.0
                && (energy < 24.0 || best_ev < 26.0);
            if should_date {
                energy = (energy + 38.0 + total_event_rec * 0.15).min(100.0);
                for s in 0..5 {
                    let rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                    stats[s] = (stats[s] + (10.0 + pal_bonus_all) * rate).min(caps[s]);
                }
                sp += 28.0;
                pal_dates_left -= 1;
                continue;
            }

            let should_rest = best_fail > 0.28 || energy < 16.0 || (energy < 34.0 && best_ev < 14.0);
            if should_rest {
                energy = (energy + 50.0).min(100.0);
                continue;
            }

            // Execute chosen training click
            if best_fail > 0.0 && rng.next_f64() < best_fail {
                energy = (energy - 10.0).clamp(0.0, 100.0);
                stats[best_f] = (stats[best_f] - 10.0).max(200.0);
                continue;
            }

            for s in 0..5 {
                if best_gain[s] > 0.0 {
                    let eff_rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                    stats[s] = (stats[s] + best_gain[s] * eff_rate).min(caps[s]);
                }
            }
            sp += best_sp;
            energy = (energy + best_ed).clamp(0.0, 100.0);
            if !is_summer {
                clicks[best_f] = clicks[best_f].saturating_add(1);
            }
            for i in 0..n_cards {
                if card_fac[i] == best_f {
                    bond[i] = (bond[i] + 7.0).min(100.0);
                }
            }
            train_count += 1;

            // Scenario mechanics triggers
            if sid == 5 && goddess_interval > 0 && train_count % goddess_interval == 0 {
                // Grand Masters Goddess Wisdom Burst (+stats on priority facility & secondary, energy, SP)
                let god_b = if goddess_lb >= 0 { 17.5 } else { 12.0 };
                for s in [best_f, if best_f == 0 { 2 } else { 0 }] {
                    let rate = if stats[s] >= 1200.0 { 0.50 } else { 1.0 };
                    stats[s] = (stats[s] + god_b * rate).min(caps[s]);
                }
                energy = (energy + 15.0).min(100.0);
                sp += 34.0;
            } else if sid == 2 && !is_junior && train_count % 7 == 0 {
                // Unity Cup Spirit Burst
                let rate = if stats[best_f] >= 1200.0 { 0.50 } else { 1.0 };
                stats[best_f] = (stats[best_f] + unity_burst_stats * rate).min(caps[best_f]);
                sp += 18.0;
            }
        }

        let qual = stats[0] * w_spd
            + stats[1] * 0.70
            + stats[2] * w_pow
            + stats[3] * w_gut
            + stats[4] * w_wit
            + sp * 0.35;
        outcomes[r_idx] = RolloutOutcome { stats, sp, quality: qual };
    }

    outcomes[..n_roll].sort_unstable_by(|a, b| a.quality.total_cmp(&b.quality));

    let p50 = &outcomes[n_roll / 2];
    let p75 = &outcomes[(n_roll * 3) / 4];

    // Upper-middle band [50%..82%] represents a realistic good Class 6 career run kept for Team Trials
    let (lo, hi) = if n_roll == 3 {
        (1, 3)
    } else {
        let l = n_roll / 2;
        let h = ((n_roll * 82) / 100).max(l + 1).min(n_roll);
        (l, h)
    };
    let band_n = (hi - lo) as f64;
    let mut avg_stats = [0.0_f64; 5];
    let mut avg_sp = 0.0_f64;
    for o in &outcomes[lo..hi] {
        for s in 0..5 {
            avg_stats[s] += o.stats[s];
        }
        avg_sp += o.sp;
    }
    for s in 0..5 {
        avg_stats[s] /= band_n;
    }
    avg_sp /= band_n;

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
            (avg_stats[0].round() as i32).clamp(350, caps[0] as i32),
            (avg_stats[1].round() as i32).clamp(320, caps[1] as i32),
            (avg_stats[2].round() as i32).clamp(350, caps[2] as i32),
            (avg_stats[3].round() as i32).clamp(280, caps[3] as i32),
            (avg_stats[4].round() as i32).clamp(350, caps[4] as i32),
        ],
        stats_p50: [
            (p50.stats[0].round() as i32).clamp(350, caps[0] as i32),
            (p50.stats[1].round() as i32).clamp(320, caps[1] as i32),
            (p50.stats[2].round() as i32).clamp(350, caps[2] as i32),
            (p50.stats[3].round() as i32).clamp(280, caps[3] as i32),
            (p50.stats[4].round() as i32).clamp(350, caps[4] as i32),
        ],
        stats_p75: [
            (p75.stats[0].round() as i32).clamp(350, caps[0] as i32),
            (p75.stats[1].round() as i32).clamp(320, caps[1] as i32),
            (p75.stats[2].round() as i32).clamp(350, caps[2] as i32),
            (p75.stats[3].round() as i32).clamp(280, caps[3] as i32),
            (p75.stats[4].round() as i32).clamp(350, caps[4] as i32),
        ],
        sp_budget: (avg_sp.round() as i32).clamp(sp_min, sp_max),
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
            hint_freq: 30.0,
            failure_prot: 0.0,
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

    #[test]
    fn phased_mc_rewards_initial_friendship_and_failure_protection() {
        let gm = MasterScenario {
            scenario_id: 5,
            cap_speed: 1500,
            cap_stamina: 1400,
            cap_power: 1500,
            cap_guts: 1300,
            cap_wit: 1300,
            ..Default::default()
        };
        let mut deck_high_bond = vec![
            mk_mlb(30028, 0, 25.0, 15.0, 100.0, 0.0),
            mk_mlb(30101, 0, 35.0, 10.0, 80.0, 2.0),
            mk_mlb(30057, 0, 25.0, 10.0, 50.0, 0.0),
            mk_mlb(30134, 4, 35.0, 20.0, 50.0, 1.0),
            mk_mlb(30066, 4, 30.0, 10.0, 50.0, 0.0),
            mk_mlb(30137, 5, 25.0, 0.0, 0.0, 1.0),
        ];
        let mut deck_zero_bond = deck_high_bond.clone();
        for c in &mut deck_high_bond {
            c.init_friend = 35.0;
        }
        for c in &mut deck_zero_bond {
            c.init_friend = 0.0;
        }
        let r_hi = simulate_career_mc(&deck_high_bond, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 150, 24);
        let r_lo = simulate_career_mc(&deck_zero_bond, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 150, 24);
        let sum_hi: i32 = r_hi.stats.iter().sum();
        let sum_lo: i32 = r_lo.stats.iter().sum();
        assert!(sum_hi > sum_lo + 15, "high init_friend ({}) should beat zero init_friend ({})", sum_hi, sum_lo);

        // Failure protection lowers fail chance on low-energy rainbows
        let mut deck_fp = deck_high_bond.clone();
        for c in &mut deck_fp {
            c.failure_prot = 35.0;
        }
        let r_fp = simulate_career_mc(&deck_fp, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 150, 24);
        assert!(r_fp.stats.iter().sum::<i32>() >= sum_hi, "failure protection should preserve or improve stats");

        // CRN determinism check
        let r_hi2 = simulate_career_mc(&deck_high_bond, None, 3, [36.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 150, 24);
        assert_eq!(r_hi.stats, r_hi2.stats);
        assert_eq!(r_hi.sp_budget, r_hi2.sp_budget);

        // High affinity beats zero affinity on inspiration stats
        let r_aff_hi = simulate_career_mc(&deck_high_bond, None, 3, [108.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 220, 32);
        let r_aff_lo = simulate_career_mc(&deck_high_bond, None, 3, [108.0, 0.0, 72.0, 0.0, 0.0], 1, Some(&gm), 0.0, None, 40, 32);
        let sum_ah: i32 = r_aff_hi.stats.iter().sum();
        let sum_al: i32 = r_aff_lo.stats.iter().sum();
        assert!(sum_ah >= sum_al, "higher affinity ({}) should not lose to lower affinity ({})", sum_ah, sum_al);
    }
}
