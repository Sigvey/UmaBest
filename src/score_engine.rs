use crate::models::*;
use crate::skill_eval::{wit_activation_rate, SkillEvaluation};
use std::collections::HashMap;

pub const DEFAULT_OPPONENT_BONUS_PCT: f64 = 15.0;
pub const DEFAULT_WIN_STREAK_PCT: f64 = 2.8;
pub const TOP_OPPONENT_RATING_FACTOR: f64 = 1.06;
pub const AVG_OPPONENT_RATING_FACTOR: f64 = 1.01;
pub const WEEKLY_HIGH_SCORE_Z: f64 = 1.75;
pub const TOP_OPP_ROLL_SIGMA_FACTOR: f64 = 0.014;
pub const MID_OPP_ROLL_SIGMA_FACTOR: f64 = 0.010;

pub const PLACEMENT_PTS_TABLE: [f64; 12] = [
    10000.0, 8000.0, 7000.0, 6000.0, 5000.0, 4000.0, 4000.0, 3000.0, 3000.0, 2000.0, 2000.0, 2000.0,
];

pub fn compute_account_support_bonus_pct(master: &MasterData, account: &AccountData) -> (f64, f64) {
    if account.owned_supports.is_empty() {
        return (0.0, compute_total_team_multiplier(0.0, DEFAULT_OPPONENT_BONUS_PCT, 0.0));
    }
    let default_milestones = [
        SupportBonusMilestone { level: 20, score_rate_bp: 1 },
        SupportBonusMilestone { level: 25, score_rate_bp: 2 },
        SupportBonusMilestone { level: 30, score_rate_bp: 2 },
        SupportBonusMilestone { level: 35, score_rate_bp: 2 },
        SupportBonusMilestone { level: 40, score_rate_bp: 3 },
        SupportBonusMilestone { level: 45, score_rate_bp: 5 },
        SupportBonusMilestone { level: 50, score_rate_bp: 5 },
    ];
    let milestones = if master.support_bonus_milestones.is_empty() {
        &default_milestones[..]
    } else {
        master.support_bonus_milestones.as_slice()
    };

    let mut total_bp: i64 = 0;
    for osc in &account.owned_supports {
        let lv = osc.level.max(0);
        for m in milestones {
            if lv >= m.level {
                total_bp += m.score_rate_bp as i64;
            }
        }
    }
    let support_bonus_pct = ((total_bp as f64) / 100.0 * 100.0).round() / 100.0;
    let base_team_mult = compute_total_team_multiplier(support_bonus_pct, DEFAULT_OPPONENT_BONUS_PCT, 0.0);
    (support_bonus_pct, base_team_mult)
}

pub fn compute_opponent_bonus_pct_scaled(team_rating: i32, factor: f64) -> f64 {
    if team_rating <= 0 {
        return DEFAULT_OPPONENT_BONUS_PCT;
    }
    let raw = ((team_rating as f64) * factor / 200_000.0) * 100.0;
    (raw.clamp(10.0, 350.0) * 10.0).round() / 10.0
}

pub fn compute_total_team_multiplier(support_bonus_pct: f64, opp_bonus_pct: f64, win_streak_pct: f64) -> f64 {
    let raw = 1.0 + support_bonus_pct / 100.0 + opp_bonus_pct / 100.0 + win_streak_pct / 100.0;
    (raw * 10000.0).round() / 10000.0
}

pub fn compute_additive_multiplier(base_team_multiplier: f64, is_ace: bool) -> f64 {
    if is_ace {
        base_team_multiplier + 0.10
    } else {
        base_team_multiplier
    }
}

pub fn eff_stat(stat: i32) -> f64 {
    let x = stat as f64;
    if x <= 1200.0 {
        x
    } else {
        1200.0 + 0.5 * (x - 1200.0)
    }
}

/// Official Rushed probability from game mechanics:
/// P(rushed) = (6.5 / log10(0.1 * Wit + 1))^2 %
pub fn rushed_probability(wit: i32) -> f64 {
    let w = (wit as f64).max(100.0);
    let denom = (0.1 * w + 1.0).log10().max(0.5);
    let pct = (6.5 / denom).powi(2);
    (pct / 100.0).clamp(0.04, 0.45)
}

pub fn stat_eval_score(stat: i32) -> i32 {
    const TABLE: [(i32, i32); 21] = [
        (0, 0),
        (100, 78),
        (200, 227),
        (300, 418),
        (400, 648),
        (500, 986),
        (600, 1261),
        (700, 1573),
        (800, 1916),
        (900, 2321),
        (1000, 2781),
        (1100, 3288),
        (1200, 3841),
        (1300, 4550),
        (1400, 5340),
        (1500, 6210),
        (1600, 7160),
        (1700, 8190),
        (1800, 9300),
        (1900, 10490),
        (2000, 11750),
    ];
    let s = stat.clamp(0, 2000);
    for w in TABLE.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if s >= x0 && s <= x1 {
            let t = (s - x0) as f64 / (x1 - x0) as f64;
            return (y0 as f64 + (y1 - y0) as f64 * t).round() as i32;
        }
    }
    11750
}

pub fn precompute_skill_rank_grade(master: &MasterData, skill_id: i32, is_gold_or_evolved: bool) -> i32 {
    let gv = master.skills.get(&skill_id).map(|s| s.grade_value).unwrap_or(0);
    let base_gv = if gv > 0 {
        gv as f64
    } else if is_gold_or_evolved {
        508.0
    } else {
        217.0
    };
    (base_gv * 1.10).round() as i32
}

pub fn estimate_runner_rank_score_fast(
    stats: [i32; 5],
    non_unique_skill_grade_sum: i32,
    chara_rarity: i32,
    unique_lv: i32,
) -> i32 {
    let mut total = 0_i32;
    for &st in &stats {
        total += stat_eval_score(st);
    }
    let lv = unique_lv.clamp(1, 6);
    total += if chara_rarity >= 3 { 170 * lv } else { 120 * lv };
    total + non_unique_skill_grade_sum
}

pub fn estimate_runner_rank_score(
    master: &MasterData,
    stats: &HashMap<String, i32>,
    evaluated_skills: &[SkillEvaluation],
    chara_rarity: i32,
    unique_lv: i32,
) -> i32 {
    let mut total = 0_i32;
    for k in ["Speed", "Stamina", "Power", "Guts", "Wit"] {
        total += stat_eval_score(stats.get(k).copied().unwrap_or(600));
    }
    let lv = unique_lv.clamp(1, 6);
    total += if chara_rarity >= 3 { 170 * lv } else { 120 * lv };
    for se in evaluated_skills {
        if se.is_native_unique || !se.is_compatible {
            continue;
        }
        total += precompute_skill_rank_grade(master, se.skill_id, se.is_gold_or_evolved);
    }
    total
}

/// Official `master.mdb` `team_stadium_evaluation_rate` lookup:
/// proper_type 1 = Surface, 2 = Distance, 3 = Style (rank 1..8 -> G..S).
pub fn team_stadium_eval_rate(proper_type: i32, apt: i32) -> f64 {
    if proper_type == 3 {
        match apt {
            x if x >= 8 => 1.02,
            7 => 1.00,
            6 => 0.95,
            5 => 0.90,
            4 => 0.85,
            3 => 0.80,
            2 => 0.75,
            _ => 0.70,
        }
    } else {
        match apt {
            x if x >= 8 => 1.02,
            7 => 1.00,
            6 => 0.90,
            5 => 0.70,
            4 => 0.60,
            3 => 0.50,
            2 => 0.40,
            _ => 0.30,
        }
    }
}

pub fn effective_team_runner_rating(rank_score: i32, surf_apt: i32, dist_apt: i32, dist_s_prob: f64, st_apt: i32) -> i32 {
    let surf_r = team_stadium_eval_rate(1, surf_apt);
    let dist_r = if dist_apt >= 8 {
        1.02
    } else if dist_apt == 7 {
        1.0 + 0.02 * dist_s_prob.clamp(0.0, 1.0)
    } else {
        team_stadium_eval_rate(2, dist_apt)
    };
    let style_r = team_stadium_eval_rate(3, st_apt);
    ((rank_score as f64) * surf_r * dist_r * style_r).floor() as i32
}

pub fn style_hp_coef(style_id: i32) -> f64 {
    match style_id {
        1 => 0.95,  // Front
        2 => 0.89,  // Pace
        3 => 1.00,  // Late
        4 => 0.995, // End
        _ => 0.95,
    }
}

pub fn course_hp_requirement(distance: i32, ground: i32, spd: i32, gut: i32, dist_apt: i32, dist_s_prob: f64) -> (f64, f64) {
    let d = (distance as f64).clamp(1000.0, 3600.0);
    let v0 = 20.0 - (d - 2000.0) / 1000.0;
    let dist_v_mult = if dist_apt >= 8 {
        1.05
    } else if dist_apt == 7 {
        1.0 + 0.05 * dist_s_prob.clamp(0.0, 1.0)
    } else if dist_apt == 6 {
        0.90
    } else {
        0.80
    };
    let s_eff = eff_stat(spd);
    let g_eff = eff_stat(gut).max(200.0);
    let v_mid = v0 * 0.985;
    let v_spurt = v0 * 1.05 + (500.0 * s_eff).sqrt() * 0.002 * dist_v_mult;
    let guts_drain = 1.0 + 200.0 / (600.0 * g_eff).sqrt();
    let ground_mod = if ground == 2 { 1.015 } else { 1.01 };

    let t_mid = (d * 2.0 / 3.0) / v_mid.max(12.0);
    let t_late = (d / 3.0) / v_spurt.max(12.0);
    let mid_rate = 20.0 * ground_mod * ((v_mid - v0 + 12.0) / 12.0).powi(2);
    let late_rate = 20.0 * ground_mod * guts_drain * ((v_spurt - v0 + 12.0) / 12.0).powi(2);
    let req_hp_normal = (mid_rate * t_mid + late_rate * t_late) * 1.015;

    // Rushed (kakari) causes runner to surge (+3% target speed) and consume 1.6x HP for ~7.5-11.5s (~3.5-5% HP total)
    let rushed_dur = (5.8 + (d / 1000.0) * 1.6).clamp(7.4, 11.5);
    let rushed_rate = 1.60 * 20.0 * ground_mod * ((v0 * 1.03 - v0 + 12.0) / 12.0).powi(2);
    let rushed_extra_hp = (rushed_rate - mid_rate).max(0.0) * rushed_dur;
    (req_hp_normal, rushed_extra_hp)
}

#[allow(clippy::too_many_arguments)]
pub fn compute_course_pool_stamina_survival(
    pool: &TrackPoolStats,
    cat_index: usize,
    style_id: i32,
    dist_apt: i32,
    dist_s_prob: f64,
    spd: i32,
    sta: i32,
    gut: i32,
    wit: i32,
    recovery_hp_pct: f64,
) -> (f64, f64) {
    let fallback;
    let courses: &[CourseSpec] = if pool.courses.is_empty() {
        fallback = default_course_specs(cat_index);
        &fallback
    } else {
        &pool.courses
    };
    let n = courses.len().max(1) as f64;
    let p_rushed = rushed_probability(wit);
    let c_style = style_hp_coef(style_id);
    let sta_eff = eff_stat(sta);
    let rec_mult = 1.0 + recovery_hp_pct.clamp(0.0, 0.35);

    let mut surv_sum = 0.0_f64;
    let mut deficit_sum = 0.0_f64;
    for c in courses {
        let max_hp = 0.8 * c_style * sta_eff + (c.distance as f64);
        let eff_hp = max_hp * rec_mult;
        let (req_norm, rush_extra) = course_hp_requirement(c.distance, c.ground, spd, gut, dist_apt, dist_s_prob);
        let r_norm = (eff_hp / req_norm).clamp(0.45, 1.02);
        let s_norm = if r_norm < 1.0 { r_norm.powf(1.65) } else { r_norm };
        let r_rush = (eff_hp / (req_norm + rush_extra)).clamp(0.45, 1.02);
        let s_rush = if r_rush < 1.0 { r_rush.powf(1.65) } else { r_rush };
        surv_sum += (1.0 - p_rushed) * s_norm + p_rushed * s_rush;

        let expected_req = req_norm + p_rushed * rush_extra;
        deficit_sum += (1.0 - (eff_hp / expected_req).min(1.0)).max(0.0);
    }
    (surv_sum / n, deficit_sum / n)
}

pub fn estimate_pool_required_stamina(
    pool: &TrackPoolStats,
    cat_index: usize,
    style_id: i32,
    target_spd: i32,
    target_gut: i32,
    recovery_hp_pct: f64,
) -> f64 {
    let fallback;
    let courses: &[CourseSpec] = if pool.courses.is_empty() {
        fallback = default_course_specs(cat_index);
        &fallback
    } else {
        &pool.courses
    };
    let n = courses.len().max(1) as f64;
    let c_style = style_hp_coef(style_id);
    let rec_mult = 1.0 + recovery_hp_pct.clamp(0.0, 0.35);
    let mut sum_sta = 0.0_f64;
    for c in courses {
        let (req_norm, rush_extra) = course_hp_requirement(c.distance, c.ground, target_spd, target_gut, 7, 0.35);
        let target_hp = (req_norm + 0.25 * rush_extra) / rec_mult;
        let needed_sta = ((target_hp - c.distance as f64) / (0.8 * c_style)).max(360.0);
        sum_sta += needed_sta;
    }
    (sum_sta / n).clamp(380.0, 1400.0)
}

#[allow(clippy::too_many_arguments)]
pub fn compute_runner_race_strength(
    pool: &TrackPoolStats,
    cat_index: usize,
    style_id: i32,
    surf_apt: i32,
    dist_apt: i32,
    dist_s_prob: f64,
    st_apt: i32,
    spd: i32,
    sta: i32,
    pow: i32,
    gut: i32,
    wit: i32,
    recovery_hp_pct: f64,
    race_perf: f64,
) -> f64 {
    let (sta_ratio, _) = compute_course_pool_stamina_survival(
        pool,
        cat_index,
        style_id,
        dist_apt,
        dist_s_prob,
        spd,
        sta,
        gut,
        wit,
        recovery_hp_pct,
    );

    let surf_mult = if surf_apt >= 7 { 1.0 } else if surf_apt == 6 { 0.85 } else if surf_apt == 5 { 0.72 } else { 0.56 };
    let dist_mult = if dist_apt >= 8 {
        1.06
    } else if dist_apt == 7 {
        1.0 + 0.06 * dist_s_prob.clamp(0.0, 1.0)
    } else if dist_apt == 6 {
        0.86
    } else {
        0.72
    };
    let style_mult = if st_apt >= 7 { 1.0 } else if st_apt == 6 { 0.90 } else { 0.78 };

    let (spd_w, pow_w) = match cat_index {
        0 => (1.24, 0.70),
        4 => (1.14, 0.90),
        2 => (1.15, 0.82),
        3 => (1.12, 0.84),
        _ => (1.18, 0.76),
    };

    let guts_term = (gut as f64).max(250.0).sqrt() * 14.0 + eff_stat(gut) * 0.08;
    (eff_stat(spd) * spd_w * dist_mult * surf_mult
        + eff_stat(pow) * pow_w * surf_mult
        + eff_stat(wit) * 0.44 * style_mult
        + guts_term)
        * sta_ratio
        + race_perf * 0.30
}

#[derive(Clone, Debug, Default)]
pub struct CategoryRaceOutcome {
    pub runner_placement_pts: [f64; 3],
    pub runner_win_margin_pts: [f64; 3],
    pub runner_std_time_pts: [f64; 3],
    pub runner_placement_var: [f64; 3],
    pub cat_placement_std_var: f64,
    pub sweep_bonus_var: f64,
    pub p_win: f64,
    pub sweep_bonus_base: f64,
}

/// Exact 224-state Plackett-Luce 12-runner category model.
/// Guarantees sum(P(1st)) <= 1.0 and max total placement pts <= 25,000,
/// while tracking Winning Margin (cond 1), Beat Target Time (cond 4, cap 2000),
/// and exact 1st & 2nd moments (including negative inter-runner covariances).
pub fn score_category_race(
    runner_strengths: &[f64],
    runner_dist_apts: &[i32],
    runner_dist_s_probs: &[f64],
    opp_team_rating: i32,
) -> CategoryRaceOutcome {
    let n_yours = runner_strengths.len().min(3);
    let mut out = CategoryRaceOutcome::default();
    if n_yours == 0 {
        return out;
    }

    let avg_opp_rating = (opp_team_rating as f64) / 15.0;
    // Piecewise-concave rating->strength curve reflecting post-1200 stat halving and superlinear stat_eval_score
    let opp_strength = if avg_opp_rating <= 19_000.0 {
        1540.0 + avg_opp_rating * 0.104
    } else {
        1540.0 + 19_000.0 * 0.104 + (avg_opp_rating - 19_000.0) * 0.068
    };
    let npc_strength = (1500.0 + avg_opp_rating * 0.045).min(opp_strength - 1150.0);
    let temp = 340.0_f64;

    let mut ref_s = opp_strength;
    for &s in runner_strengths.iter().take(n_yours) {
        if s > ref_s {
            ref_s = s;
        }
    }

    let mut w_y = [0.0_f64; 3];
    for i in 0..n_yours {
        w_y[i] = ((runner_strengths[i] - ref_s) / temp).exp();
    }
    let w_opp = ((opp_strength - ref_s) / temp).exp();
    let w_npc = ((npc_strength - ref_s) / temp).exp();

    let mut st_at_rank = [[0.0_f64; 12]; 3];
    let mut margin_on_win = [0.0_f64; 3];
    let mut x_val = [[0.0_f64; 12]; 3];
    for i in 0..n_yours {
        let p_s = if runner_dist_apts.get(i).copied().unwrap_or(7) >= 8 {
            1.0
        } else {
            runner_dist_s_probs.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0)
        };
        let s_bonus = 1.0 + 0.04 * p_s;
        // Excess time margin over official race_course_set finish_time_max, clamped to 2000pt cap after rank offset
        let raw_time_margin = ((runner_strengths[i] - 1850.0) * 1.15 * s_bonus).max(200.0);
        let edge = (runner_strengths[i] - opp_strength) / temp;
        // Real cond 1 Winning Margin distribution (mostly 1/2L..3L -> ~1450..1850 avg per 1st place)
        margin_on_win[i] = (1450.0
            + 180.0 * (-edge * edge * 0.5).exp()
            + 300.0 * (edge.max(0.0) / (edge.max(0.0) + 1.5)))
        .clamp(1400.0, 1950.0);
        for r in 0..12 {
            st_at_rank[i][r] = (raw_time_margin - (r as f64) * 95.0).clamp(0.0, 2000.0);
            let win_m = if r == 0 { margin_on_win[i] } else { 0.0 };
            x_val[i][r] = PLACEMENT_PTS_TABLE[r] + st_at_rank[i][r] + win_m;
        }
    }

    let full_mask = (1_usize << n_yours) - 1;
    // dp[mask][opp_left][npc_left], plus 1st & 2nd moments of total (placement + std_time + win_margin)
    let mut dp = [[[0.0_f64; 7]; 4]; 8];
    let mut dp_s1 = [[[0.0_f64; 7]; 4]; 8];
    let mut dp_s2 = [[[0.0_f64; 7]; 4]; 8];
    dp[full_mask][3][6] = 1.0;

    let mut pos_prob = [[0.0_f64; 12]; 3];
    let mut p_123 = 0.0_f64;
    let mut p_top5_all = 0.0_f64;
    let mut p_12 = 0.0_f64;

    for rank in 0..12_usize {
        if rank == 2 {
            for opp_l in 0..=3 {
                for npc_l in 0..=6 {
                    for mask in 0..8_usize {
                        if full_mask.count_ones() - (mask.count_ones()) == 2 && dp[mask][opp_l][npc_l] > 0.0 {
                            p_12 += dp[mask][opp_l][npc_l];
                        }
                    }
                }
            }
        }
        if rank == 3 {
            p_123 = dp[0][3][6];
        }
        if rank == 5 {
            let mut sum_top5 = 0.0;
            for opp_l in 0..=3 {
                for npc_l in 0..=6 {
                    sum_top5 += dp[0][opp_l][npc_l];
                }
            }
            p_top5_all = sum_top5;
        }

        let mut next_dp = [[[0.0_f64; 7]; 4]; 8];
        let mut next_s1 = [[[0.0_f64; 7]; 4]; 8];
        let mut next_s2 = [[[0.0_f64; 7]; 4]; 8];
        for mask in 0..8_usize {
            for opp_l in 0..=3_usize {
                for npc_l in 0..=6_usize {
                    let cur = dp[mask][opp_l][npc_l];
                    if cur <= 1e-12 {
                        continue;
                    }
                    let cur_s1 = dp_s1[mask][opp_l][npc_l];
                    let cur_s2 = dp_s2[mask][opp_l][npc_l];
                    let mut total_w = (opp_l as f64) * w_opp + (npc_l as f64) * w_npc;
                    for i in 0..n_yours {
                        if (mask & (1 << i)) != 0 {
                            total_w += w_y[i];
                        }
                    }
                    if total_w <= 1e-12 {
                        continue;
                    }
                    for i in 0..n_yours {
                        if (mask & (1 << i)) != 0 {
                            let ratio = w_y[i] / total_w;
                            let v = x_val[i][rank];
                            let m2 = mask ^ (1 << i);
                            pos_prob[i][rank] += cur * ratio;
                            next_dp[m2][opp_l][npc_l] += cur * ratio;
                            next_s1[m2][opp_l][npc_l] += (cur_s1 + v * cur) * ratio;
                            next_s2[m2][opp_l][npc_l] += (cur_s2 + 2.0 * v * cur_s1 + v * v * cur) * ratio;
                        }
                    }
                    if opp_l > 0 {
                        let ratio = (opp_l as f64) * w_opp / total_w;
                        next_dp[mask][opp_l - 1][npc_l] += cur * ratio;
                        next_s1[mask][opp_l - 1][npc_l] += cur_s1 * ratio;
                        next_s2[mask][opp_l - 1][npc_l] += cur_s2 * ratio;
                    }
                    if npc_l > 0 {
                        let ratio = (npc_l as f64) * w_npc / total_w;
                        next_dp[mask][opp_l][npc_l - 1] += cur * ratio;
                        next_s1[mask][opp_l][npc_l - 1] += cur_s1 * ratio;
                        next_s2[mask][opp_l][npc_l - 1] += cur_s2 * ratio;
                    }
                }
            }
        }
        dp = next_dp;
        dp_s1 = next_s1;
        dp_s2 = next_s2;
    }

    let mean_sum = dp_s1[0][0][0];
    let mut exact_var_sum = (dp_s2[0][0][0] - mean_sum * mean_sum).max(0.0);
    let mut marg_var = [0.0_f64; 3];
    let mut p_win = 0.0;
    for i in 0..n_yours {
        p_win += pos_prob[i][0];
        let mut pl_pts = 0.0;
        let mut st_pts = 0.0;
        let mut x1 = 0.0;
        let mut x2 = 0.0;
        for r in 0..12 {
            let pr = pos_prob[i][r];
            pl_pts += pr * PLACEMENT_PTS_TABLE[r];
            st_pts += pr * st_at_rank[i][r];
            let v = x_val[i][r];
            x1 += pr * v;
            x2 += pr * v * v;
        }
        let margin_cond_var = pos_prob[i][0] * 490_000.0;
        exact_var_sum += margin_cond_var;
        marg_var[i] = (x2 - x1 * x1).max(0.0) + margin_cond_var;
        out.runner_placement_pts[i] = pl_pts.round();
        out.runner_win_margin_pts[i] = (pos_prob[i][0] * margin_on_win[i]).round();
        out.runner_std_time_pts[i] = st_pts.clamp(0.0, 2000.0).round();
    }

    let sum_marg: f64 = marg_var.iter().sum();
    let cov_scale = if sum_marg > 1.0 {
        (exact_var_sum / sum_marg).clamp(0.25, 1.0)
    } else {
        1.0
    };
    for i in 0..n_yours {
        out.runner_placement_var[i] = marg_var[i] * cov_scale;
    }
    out.cat_placement_std_var = exact_var_sum;

    let p_top5_only = (p_top5_all - p_123).max(0.0);
    let p_12_only = (p_12 - p_top5_all).max(0.0);
    out.p_win = p_win.clamp(0.0, 0.99);
    let e_sw = 5000.0 * p_123 + 4000.0 * p_top5_only + 3000.0 * p_12_only;
    let e_sw2 = 25_000_000.0 * p_123 + 16_000_000.0 * p_top5_only + 9_000_000.0 * p_12_only;
    out.sweep_bonus_var = (e_sw2 - e_sw * e_sw).max(0.0);
    out.sweep_bonus_base = e_sw.round();
    out
}

/// Exact 32-state enumeration of 5-race Win Streak Bonus mean/variance AND Match Victory probability (>=3 wins).
/// Official cond 4 streaks: [0%, +2%, +3%, +4%, +5%]; loss resets streak to 0.
pub fn expected_ticket_win_stats(p_wins: &[f64]) -> (f64, f64, f64, f64) {
    let streak_bonuses = [0.0, 2.0, 3.0, 4.0, 5.0];
    let mut pw = [0.0_f64; 5];
    for i in 0..p_wins.len().min(5) {
        pw[i] = p_wins[i].clamp(0.0, 1.0);
    }

    let mut mean = 0.0_f64;
    let mut mean_sq = 0.0_f64;
    let mut p_match_win = 0.0_f64;
    for bits in 0..32_u32 {
        let mut prob = 1.0_f64;
        let mut streak = 0_usize;
        let mut sum_pct = 0.0_f64;
        for r in 0..5_usize {
            if ((bits >> r) & 1) != 0 {
                prob *= pw[r];
                sum_pct += streak_bonuses[streak];
                streak = (streak + 1).min(4);
            } else {
                prob *= 1.0 - pw[r];
                streak = 0;
            }
        }
        if prob <= 1e-12 {
            continue;
        }
        if bits.count_ones() >= 3 {
            p_match_win += prob;
        }
        let avg_pct = sum_pct / 5.0;
        mean += prob * avg_pct;
        mean_sq += prob * avg_pct * avg_pct;
    }

    let rounded_mean = (mean * 100.0).round() / 100.0;
    let var_pct_sq = (mean_sq - mean * mean).max(0.0);
    let p_mv = p_match_win.clamp(0.0, 1.0);
    let mv_var = (p_mv * (1.0 - p_mv)).max(0.0);
    (rounded_mean, var_pct_sq, p_mv, mv_var)
}

pub fn compute_skill_activation_variance(evaluated_skills: &[SkillEvaluation]) -> f64 {
    let mut var = 0.0_f64;
    for se in evaluated_skills {
        if !se.is_compatible {
            continue;
        }
        let p = se.effective_proc_prob.clamp(0.0, 1.0);
        var += p * (1.0 - p) * se.base_trigger_pts * se.base_trigger_pts;
    }
    var
}

pub fn compute_positioning_and_start_stats(
    wit: i32,
    spd: i32,
    st_apt: i32,
    has_concentration: bool,
    has_style_clash: bool,
) -> (f64, f64, f64) {
    let style_mult = if st_apt >= 7 { 1.0 } else if st_apt == 6 { 0.90 } else { 0.78 };
    let mut pos_prob = (0.52 + (eff_stat(wit) / 1400.0) * 0.12 + (eff_stat(spd) / 1600.0) * 0.08) * style_mult;
    if has_style_clash {
        pos_prob *= 0.50;
    }
    let pos_clamped = pos_prob.clamp(0.18, 0.75);
    let good_pos_pts = (2000.0 * pos_clamped).round();
    // Two separate 1000-pt checkpoints (Mid-Race & Late-Race): Var = 2 * p * (1 - p) * 1000^2
    let pos_var = pos_clamped * (1.0 - pos_clamped) * 2_000_000.0;

    // Official Uniform(0, 0.10s) start delay: <=0.02s Strong Start (+1000), >=0.08s Late Start (-500);
    // Concentration scales delay by 0.4x -> 50% Strong Start, 0% Late Start when triggered.
    let wit_rate = wit_activation_rate(wit);
    let (p_good_start, p_late_start) = if has_concentration {
        (0.20 + 0.30 * wit_rate, 0.20 * (1.0 - wit_rate))
    } else {
        (0.20, 0.20)
    };
    let p_g = p_good_start.clamp(0.0, 1.0);
    let p_l = p_late_start.clamp(0.0, 1.0 - p_g);
    let e1 = 1000.0 * p_g - 500.0 * p_l;
    let e2 = 1_000_000.0 * p_g + 250_000.0 * p_l;
    let start_var = (e2 - e1 * e1).max(0.0);

    let p_rushed = rushed_probability(wit);
    let rushed_var = p_rushed * (1.0 - p_rushed) * 10_000.0;
    let start_calm = (1000.0 * p_good_start - 500.0 * p_late_start - 100.0 * p_rushed).clamp(-50.0, 950.0);

    (good_pos_pts, start_calm, pos_var + start_var + rushed_var)
}

/// Exact finite-difference marginal Team Rank value (in base-TT points per +1 Rating):
/// balances Opponent Bonus multiplier gain (+R) against stronger-opponent Plackett-Luce placement loss (-R).
pub fn compute_marginal_rank_value(
    team_rating: i32,
    support_bonus_pct: f64,
    avg_non_placement_base: f64,
    avg_runner_strength: f64,
) -> f64 {
    let r0 = team_rating.max(150_000);
    let r1 = r0 + 1000;
    let non_pl = avg_non_placement_base.max(6000.0);

    let eval_at = |r: i32| -> (f64, f64) {
        let opp_r = ((r as f64) * TOP_OPPONENT_RATING_FACTOR).round() as i32;
        let out = score_category_race(&[avg_runner_strength; 3], &[7; 3], &[0.35; 3], opp_r);
        let opp_pct = compute_opponent_bonus_pct_scaled(r, TOP_OPPONENT_RATING_FACTOR);
        let (streak_pct, _, p_match_win, _) = expected_ticket_win_stats(&[out.p_win; 5]);
        let mult = compute_total_team_multiplier(support_bonus_pct, opp_pct, streak_pct);
        let pl_sum: f64 = out.runner_placement_pts.iter().sum();
        let wm_sum: f64 = out.runner_win_margin_pts.iter().sum();
        let st_sum: f64 = out.runner_std_time_pts.iter().sum();
        let cat_base = 3.0 * non_pl + pl_sum + wm_sum + st_sum + out.sweep_bonus_base;
        let match_victory_pts = p_match_win * 10_000.0 * (1.0 + support_bonus_pct / 100.0 + opp_pct / 100.0);
        let total_tt = 5.0 * (cat_base * mult) + match_victory_pts;
        (total_tt, mult)
    };

    let (tt0, mult0) = eval_at(r0);
    let (tt1, _) = eval_at(r1);
    let d_mult_tt = (tt1 - tt0) / 1000.0;
    (d_mult_tt / mult0.max(1.0)).clamp(0.015, 0.35)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SlotRunnerSummary {
    pub style_id: i32,
    pub race_strength: f64,
    pub rank_score: i32,
    pub surf_apt: i32,
    pub dist_apt: i32,
    pub dist_s_prob: f64,
    pub st_apt: i32,
    pub speed: i32,
    pub wit: i32,
    pub skill_pts: f64,
    pub skill_var: f64,
    pub has_concentration: bool,
    pub extra_penalty_base: f64,
}

#[derive(Clone, Debug, Default)]
pub struct TeamWeeklyEval {
    pub team_rating: i32,
    pub opp_bonus_pct: f64,
    pub streak_bonus_pct: f64,
    pub team_multiplier: f64,
    pub avg_total_score: f64,
    pub peak_total_score: f64,
    pub ticket_sigma: f64,
    pub objective_score: f64,
    pub outcomes: [CategoryRaceOutcome; 5],
    pub ace_slot: [usize; 5],
    pub has_clash: [[bool; 3]; 5],
    pub runner_avg: [[f64; 3]; 5],
    pub runner_peak: [[f64; 3]; 5],
    pub runner_sigma: [[f64; 3]; 5],
    pub cat_bonus_avg: [f64; 5],
    pub cat_bonus_peak: [f64; 5],
    pub cat_avg: [f64; 5],
    pub cat_peak: [f64; 5],
}

pub fn evaluate_team_15_for_factor(
    grid: &[[Option<SlotRunnerSummary>; 3]; 5],
    support_bonus_pct: f64,
    opp_factor: f64,
    prefer_style_diversity: bool,
    fixed_ace_slot0: bool,
) -> TeamWeeklyEval {
    let mut out = TeamWeeklyEval::default();

    let mut team_rating = 0_i32;
    let mut extra_pen_sum = 0.0_f64;
    let mut clash_pair_count = 0.0_f64;

    for row in grid {
        for cell in row.iter().flatten() {
            let s_apt = if cell.surf_apt > 0 { cell.surf_apt } else { 7 };
            let d_apt = if cell.dist_apt > 0 { cell.dist_apt } else { 7 };
            let st_a = if cell.st_apt > 0 { cell.st_apt } else { 7 };
            team_rating += effective_team_runner_rating(cell.rank_score, s_apt, d_apt, cell.dist_s_prob, st_a);
            extra_pen_sum += cell.extra_penalty_base;
        }
    }
    out.team_rating = team_rating;
    out.opp_bonus_pct = compute_opponent_bonus_pct_scaled(team_rating, opp_factor);
    let opp_rating = ((team_rating as f64) * opp_factor).round() as i32;

    let mut slot_map = [[0_usize; 3]; 5];
    let mut slot_cnt = [0_usize; 5];
    let mut runner_base = [[0.0_f64; 3]; 5];
    let mut runner_non_pl_var = [[0.0_f64; 3]; 5];
    let mut p_wins = [0.0_f64; 5];

    for cat in 0..5 {
        let mut style_cnt = [0_i32; 5];
        for sl in 0..3 {
            if let Some(r) = grid[cat][sl] {
                let s = (r.style_id as usize).min(4);
                style_cnt[s] += 1;
            }
        }
        for s in 1..=4 {
            if style_cnt[s] > 1 {
                clash_pair_count += (style_cnt[s] - 1) as f64;
            }
        }

        let mut strengths = [0.0_f64; 3];
        let mut d_apts = [7_i32; 3];
        let mut d_s_probs = [0.0_f64; 3];
        let mut n_cat = 0_usize;
        for sl in 0..3 {
            if let Some(r) = grid[cat][sl] {
                out.has_clash[cat][sl] = style_cnt[(r.style_id as usize).min(4)] > 1;
                slot_map[cat][n_cat] = sl;
                strengths[n_cat] = r.race_strength;
                d_apts[n_cat] = r.dist_apt;
                d_s_probs[n_cat] = r.dist_s_prob;
                n_cat += 1;
            }
        }
        slot_cnt[cat] = n_cat;
        if n_cat == 0 {
            continue;
        }

        let outcome = score_category_race(&strengths[..n_cat], &d_apts[..n_cat], &d_s_probs[..n_cat], opp_rating);
        p_wins[cat] = outcome.p_win;

        let mut best_ace_sl = slot_map[cat][0];
        let mut best_base = f64::NEG_INFINITY;
        for idx in 0..n_cat {
            let sl = slot_map[cat][idx];
            let r = grid[cat][sl].unwrap();
            let (good_pos, start_calm, non_sk_var) = compute_positioning_and_start_stats(
                r.wit,
                r.speed,
                r.st_apt,
                r.has_concentration,
                out.has_clash[cat][sl],
            );
            let b = (outcome.runner_placement_pts[idx]
                + outcome.runner_win_margin_pts[idx]
                + outcome.runner_std_time_pts[idx]
                + r.skill_pts
                + good_pos
                + start_calm)
                .round();
            runner_base[cat][sl] = b;
            runner_non_pl_var[cat][sl] = r.skill_var + non_sk_var;
            if b > best_base {
                best_base = b;
                best_ace_sl = sl;
            }
        }
        out.ace_slot[cat] = if fixed_ace_slot0 && grid[cat][0].is_some() { 0 } else { best_ace_sl };
        out.outcomes[cat] = outcome;
    }

    let (streak_mean, streak_var_pct_sq, p_match_win, match_win_var) = expected_ticket_win_stats(&p_wins);
    out.streak_bonus_pct = streak_mean;
    let base_mult = compute_total_team_multiplier(support_bonus_pct, out.opp_bonus_pct, streak_mean);
    out.team_multiplier = base_mult;

    // Official cond 10 Match Victory (10,000 base pts for winning >=3/5 categories) scales additively with Support + Opponent bonuses
    let match_victory_unit = 10_000.0 * (1.0 + support_bonus_pct / 100.0 + out.opp_bonus_pct / 100.0);
    let match_victory_mean = p_match_win * match_victory_unit;
    let match_victory_var = match_win_var * match_victory_unit * match_victory_unit;
    let mut win_w = [0.0_f64; 5];
    let mut sum_win_w = 0.0_f64;
    for cat in 0..5 {
        if slot_cnt[cat] > 0 {
            let w = p_wins[cat].max(0.05);
            win_w[cat] = w;
            sum_win_w += w;
        }
    }
    let win_w_denom = sum_win_w.max(1e-6);

    let mut cov_runner_race = [[0.0_f64; 3]; 5];
    let mut cov_bonus_race = [0.0_f64; 5];
    let mut var_races = 0.0_f64;
    let mut total_base_mult_subject = 0.0_f64;
    let mut avg_total = 0.0_f64;

    for cat in 0..5 {
        let n_cat = slot_cnt[cat];
        if n_cat == 0 {
            continue;
        }
        let outcome = &out.outcomes[cat];
        let mut pl_var_mult = [0.0_f64; 3];
        let mut sum_pl_var_mult = 0.0_f64;
        let mut cat_avg_r = 0.0_f64;

        for idx in 0..n_cat {
            let sl = slot_map[cat][idx];
            let m_i = compute_additive_multiplier(base_mult, sl == out.ace_slot[cat]);
            let r_avg = runner_base[cat][sl] * m_i;
            out.runner_avg[cat][sl] = r_avg;
            cat_avg_r += r_avg;
            total_base_mult_subject += runner_base[cat][sl];

            let pv = outcome.runner_placement_var[idx] * m_i * m_i;
            let npv = runner_non_pl_var[cat][sl] * m_i * m_i;
            pl_var_mult[idx] = pv;
            sum_pl_var_mult += pv;
            out.runner_sigma[cat][sl] = (pv + npv).sqrt();
            cov_runner_race[cat][sl] = pv + npv;
        }

        let share_w = win_w[cat] / win_w_denom;
        let cat_b_avg = outcome.sweep_bonus_base * base_mult + share_w * match_victory_mean;
        out.cat_bonus_avg[cat] = cat_b_avg;
        out.cat_avg[cat] = cat_avg_r + cat_b_avg;
        total_base_mult_subject += outcome.sweep_bonus_base;
        avg_total += out.cat_avg[cat];

        let var_sw_mult = outcome.sweep_bonus_var * base_mult * base_mult;
        let var_win_mult = share_w * match_victory_var;
        let cov_pl_sw = 2.0 * 0.50 * (sum_pl_var_mult * var_sw_mult).sqrt();
        let cov_pl_win = 2.0 * 0.35 * (sum_pl_var_mult * var_win_mult).sqrt();
        let cov_sw_win = 2.0 * 0.30 * (var_sw_mult * var_win_mult).sqrt();

        let pl_denom = sum_pl_var_mult.max(1.0);
        for idx in 0..n_cat {
            let sl = slot_map[cat][idx];
            let share = pl_var_mult[idx] / pl_denom;
            cov_runner_race[cat][sl] += share * (0.5 * cov_pl_sw + 0.5 * cov_pl_win);
            var_races += cov_runner_race[cat][sl];
        }
        cov_bonus_race[cat] = var_sw_mult + var_win_mult + 0.5 * cov_pl_sw + 0.5 * cov_pl_win + cov_sw_win;
        var_races += cov_bonus_race[cat];
    }

    let opp_roll_sigma_factor = if opp_factor >= 1.03 {
        TOP_OPP_ROLL_SIGMA_FACTOR
    } else {
        MID_OPP_ROLL_SIGMA_FACTOR
    };
    let opp_roll_pct_sigma = ((team_rating as f64) * opp_roll_sigma_factor / 200_000.0) * 100.0;
    let var_mm = (total_base_mult_subject * (opp_roll_pct_sigma / 100.0)).powi(2);
    let var_streak = (total_base_mult_subject * (streak_var_pct_sq.sqrt() / 100.0)).powi(2);
    let var_external = var_mm + var_streak;

    let ticket_sigma = (var_races + var_external).sqrt().max(1.0);
    out.ticket_sigma = ticket_sigma;
    out.avg_total_score = avg_total;
    out.peak_total_score = avg_total + WEEKLY_HIGH_SCORE_Z * ticket_sigma;

    let avg_denom = avg_total.max(1.0);
    for cat in 0..5 {
        let mut cat_p = 0.0_f64;
        for idx in 0..slot_cnt[cat] {
            let sl = slot_map[cat][idx];
            let mu = out.runner_avg[cat][sl];
            let cov_k = cov_runner_race[cat][sl] + (mu / avg_denom) * var_external;
            let pk = mu + WEEKLY_HIGH_SCORE_Z * (cov_k / ticket_sigma);
            out.runner_peak[cat][sl] = pk;
            cat_p += pk;
        }
        if slot_cnt[cat] > 0 {
            let mu_b = out.cat_bonus_avg[cat];
            let cov_b = cov_bonus_race[cat] + (mu_b / avg_denom) * var_external;
            let pk_b = mu_b + WEEKLY_HIGH_SCORE_Z * (cov_b / ticket_sigma);
            out.cat_bonus_peak[cat] = pk_b;
            out.cat_peak[cat] = cat_p + pk_b;
        }
    }

    let clash_pen = if prefer_style_diversity { clash_pair_count * 600.0 } else { 0.0 };
    out.objective_score = out.peak_total_score + extra_pen_sum * base_mult - clash_pen;
    out
}

pub fn evaluate_team_15_weekly_peak(
    grid: &[[Option<SlotRunnerSummary>; 3]; 5],
    support_bonus_pct: f64,
    prefer_style_diversity: bool,
    fixed_ace_slot0: bool,
) -> TeamWeeklyEval {
    let top_eval = evaluate_team_15_for_factor(
        grid,
        support_bonus_pct,
        TOP_OPPONENT_RATING_FACTOR,
        prefer_style_diversity,
        fixed_ace_slot0,
    );
    let mid_eval = evaluate_team_15_for_factor(
        grid,
        support_bonus_pct,
        AVG_OPPONENT_RATING_FACTOR,
        prefer_style_diversity,
        fixed_ace_slot0,
    );
    if mid_eval.peak_total_score > top_eval.peak_total_score {
        mid_eval
    } else {
        top_eval
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_base_tt_from_aggregates(
    pool: &TrackPoolStats,
    cat_index: usize,
    style_id: i32,
    surf_apt: i32,
    dist_apt: i32,
    dist_s_prob: f64,
    st_apt: i32,
    spd: i32,
    sta: i32,
    pow: i32,
    gut: i32,
    wit: i32,
    skill_pts: f64,
    recovery_hp_pct: f64,
    race_perf: f64,
    has_concentration: bool,
    has_style_clash: bool,
) -> (f64, f64, f64, f64, f64) {
    let raw_strength = compute_runner_race_strength(
        pool,
        cat_index,
        style_id,
        surf_apt,
        dist_apt,
        dist_s_prob,
        st_apt,
        spd,
        sta,
        pow,
        gut,
        wit,
        recovery_hp_pct,
        race_perf,
    );

    let norm = ((raw_strength - 2200.0) / 1850.0).clamp(0.0, 1.0);
    let win_margin_proxy = (norm.powf(2.0) * 450.0).round();
    let placement_pts = (2800.0 + norm.powf(1.08) * 5200.0 + win_margin_proxy).round();

    let (good_positioning_pts, start_calm, _) =
        compute_positioning_and_start_stats(wit, spd, st_apt, has_concentration, has_style_clash);

    let std_s_mult = if dist_apt >= 8 {
        1.04
    } else {
        1.0 + 0.04 * dist_s_prob.clamp(0.0, 1.0)
    };
    let std_time = ((raw_strength - 1850.0) * 1.15 * std_s_mult - 250.0).clamp(200.0, 1920.0);
    let start_and_time_pts = (std_time + start_calm).round();

    let rounded_skill_pts = skill_pts.round();
    let base_total = (placement_pts + rounded_skill_pts + good_positioning_pts + start_and_time_pts).round();
    (base_total, placement_pts, rounded_skill_pts, good_positioning_pts, start_and_time_pts)
}

#[allow(clippy::too_many_arguments)]
pub fn compute_runner_score(
    pool: &TrackPoolStats,
    cat_index: usize,
    style_id: i32,
    surf_apt: i32,
    dist_apt: i32,
    dist_s_prob: f64,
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
    base_team_multiplier: f64,
    _extra_scenario_skill_pts: f64,
    _extra_scenario_procs: f64,
) -> TtScoreBreakdown {
    let mut bd = TtScoreBreakdown {
        has_style_clash,
        projected_wit_proc_pct: (wit_activation_rate(wit) * 100.0).round() as i32,
        ..Default::default()
    };

    let mut skill_pts = 0.0;
    let mut expected_procs = 0.0;
    let mut race_perf = 0.0;
    let mut recovery_hp_pct = 0.0;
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
            let hp = if se.recovery_hp_pct > 0.0 {
                se.recovery_hp_pct
            } else if se.is_gold_or_evolved {
                0.055
            } else {
                0.015
            };
            recovery_hp_pct += hp * se.effective_proc_prob;
        }
    }
    bd.expected_skill_procs = (expected_procs * 10.0).round() / 10.0;
    bd.evolved_skill_count = evo_count;

    let (base_total, placement_pts, rounded_skill_pts, good_positioning_pts, start_and_time_pts) =
        compute_base_tt_from_aggregates(
            pool,
            cat_index,
            style_id,
            surf_apt,
            dist_apt,
            dist_s_prob,
            st_apt,
            spd,
            sta,
            pow,
            gut,
            wit,
            skill_pts,
            recovery_hp_pct,
            race_perf,
            has_concentration,
            has_style_clash,
        );
    bd.placement_pts = placement_pts;
    bd.skill_activation_pts = rounded_skill_pts;
    bd.good_positioning_pts = good_positioning_pts;
    bd.start_and_time_pts = start_and_time_pts;
    bd.base_total_pts = base_total;
    bd.ace_bonus_pts = if is_ace { (base_total * 0.10).round() } else { 0.0 };
    let total_mult = compute_additive_multiplier(base_team_multiplier, is_ace);
    bd.multiplied_total_pts = (base_total * total_mult).round();
    bd.score_range_low = (bd.multiplied_total_pts * 0.88).round();
    bd.score_range_high = (bd.multiplied_total_pts * 1.15).round();
    bd
}

pub fn apply_race_outcome_to_breakdown(
    bd: &mut TtScoreBreakdown,
    placement_pts: f64,
    std_time_pts: f64,
    wit: i32,
    spd: i32,
    st_apt: i32,
    has_concentration: bool,
    has_style_clash: bool,
    is_ace: bool,
    base_team_multiplier: f64,
) {
    let (good_positioning_pts, start_calm, _) =
        compute_positioning_and_start_stats(wit, spd, st_apt, has_concentration, has_style_clash);
    bd.good_positioning_pts = good_positioning_pts;

    bd.placement_pts = placement_pts.round();
    bd.start_and_time_pts = (std_time_pts + start_calm).round();
    let base_total = bd.placement_pts + bd.skill_activation_pts + bd.good_positioning_pts + bd.start_and_time_pts;
    bd.base_total_pts = base_total.round();
    bd.ace_bonus_pts = if is_ace { (base_total * 0.10).round() } else { 0.0 };
    let mult = compute_additive_multiplier(base_team_multiplier, is_ace);
    bd.multiplied_total_pts = (base_total * mult).round();
    bd.score_range_low = (bd.multiplied_total_pts * 0.88).round();
    bd.score_range_high = (bd.multiplied_total_pts * 1.15).round();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_sup(level: i32) -> OwnedSupportCard {
        OwnedSupportCard {
            level,
            ..Default::default()
        }
    }

    #[test]
    fn support_bonus_uses_actual_levels() {
        let master = MasterData::default();
        let mut acc = AccountData::default();
        acc.owned_supports = vec![
            mk_sup(19), // 0.00%
            mk_sup(20), // 0.01%
            mk_sup(25), // 0.03%
            mk_sup(40), // 0.10%
            mk_sup(45), // 0.15%
            mk_sup(50), // 0.20%
        ];
        let (pct, mult) = compute_account_support_bonus_pct(&master, &acc);
        assert!((pct - 0.49).abs() < 1e-6, "expected 0.49%, got {}", pct);
        assert!((mult - 1.1549).abs() < 1e-4, "expected 1.1549x, got {}", mult);
    }

    #[test]
    fn ace_multiplier_is_additive_with_team_multiplier() {
        let pool = TrackPoolStats::default();
        let bd_non_ace = compute_runner_score(&pool, 0, 1, 7, 7, 0.0, 7, 1400, 550, 1100, 650, 1100, &[], true, false, false, 1.35, 0.0, 0.0);
        let bd_ace = compute_runner_score(&pool, 0, 1, 7, 7, 0.0, 7, 1400, 550, 1100, 650, 1100, &[], true, false, true, 1.35, 0.0, 0.0);
        let expected_ace_total = (bd_ace.base_total_pts * 1.45).round();
        assert_eq!(bd_non_ace.base_total_pts, bd_ace.base_total_pts);
        assert!((bd_ace.multiplied_total_pts - expected_ace_total).abs() <= 1.0);
    }

    #[test]
    fn course_pool_stamina_survival_scales_with_distance_style_and_rushed() {
        let mut pool = TrackPoolStats::default();
        pool.courses = default_course_specs(3); // Long 2500..3600m

        // Pace (2) consumes more HP ratio (0.89x max HP) than Late (3) (1.00x max HP)
        let (surv_pace, _) = compute_course_pool_stamina_survival(&pool, 3, 2, 7, 0.0, 1400, 950, 650, 1000, 0.0);
        let (surv_late, _) = compute_course_pool_stamina_survival(&pool, 3, 3, 7, 0.0, 1400, 950, 650, 1000, 0.0);
        assert!(surv_late > surv_pace + 0.03, "late={} should exceed pace={}", surv_late, surv_pace);

        // Higher Wit lowers Rushed probability and raises expected survival on tight stamina
        let (surv_low_wit, _) = compute_course_pool_stamina_survival(&pool, 3, 2, 7, 0.0, 1400, 950, 600, 350, 0.0);
        let (surv_high_wit, _) = compute_course_pool_stamina_survival(&pool, 3, 2, 7, 0.0, 1400, 950, 600, 1200, 0.0);
        assert!(surv_high_wit > surv_low_wit + 0.004, "high_wit={} low_wit={}", surv_high_wit, surv_low_wit);

        // Gold recovery (+5.5% HP) boosts survival on Long
        let (surv_no_rec, _) = compute_course_pool_stamina_survival(&pool, 3, 2, 7, 0.0, 1400, 950, 600, 1000, 0.0);
        let (surv_gold_rec, _) = compute_course_pool_stamina_survival(&pool, 3, 2, 7, 0.0, 1400, 950, 600, 1000, 0.055);
        assert!(surv_gold_rec > surv_no_rec + 0.03, "gold_rec={} no_rec={}", surv_gold_rec, surv_no_rec);
    }

    #[test]
    fn rushed_formula_and_12runner_plackett_luce_conservation() {
        let rp = rushed_probability(1000);
        assert!((rp - 0.104).abs() < 0.015, "expected ~10.4% rushed at 1000 Wit, got {}", rp);

        let res = score_category_race(&[3800.0, 3680.0, 3580.0], &[8, 7, 7], &[1.0, 0.0, 0.0], 324_000);
        let sum_place: f64 = res.runner_placement_pts.iter().sum();
        let sum_margin: f64 = res.runner_win_margin_pts.iter().sum();
        assert!(res.p_win > 0.0 && res.p_win <= 1.0);
        assert!(sum_place <= 25000.0, "3 runners cannot exceed 1st+2nd+3rd=25000, got {}", sum_place);
        assert!(sum_place >= 14000.0, "expected solid placement pts, got {}", sum_place);
        assert!(sum_margin > 500.0, "expected positive winning margin pts, got {}", sum_margin);
    }

    #[test]
    fn opponent_bonus_and_rank_estimator_match_ug4() {
        let opp_pct = compute_opponent_bonus_pct_scaled(324_337, TOP_OPPONENT_RATING_FACTOR);
        assert!((opp_pct - 171.9).abs() <= 2.5, "expected ~171.9%, got {}", opp_pct);

        let master = MasterData::default();
        assert_eq!(master.resolve_team_rank(324_337), "UG4");
    }

    #[test]
    fn symmetric_match_at_equal_rating_gives_balanced_win_rate() {
        // 3 realistic UG4 runners (avg_opp = 330,000 / 15 = 22,000 -> opp_strength = 3,720)
        let res = score_category_race(&[3720.0, 3720.0, 3720.0], &[7, 7, 7], &[0.35, 0.35, 0.35], 330_000);
        assert!(
            res.p_win >= 0.42 && res.p_win <= 0.58,
            "symmetric match should win ~50%, got p_win={}",
            res.p_win
        );
    }

    #[test]
    fn plackett_luce_exact_variance_captures_negative_covariance() {
        let out = score_category_race(&[3800.0, 3680.0, 3580.0], &[8, 7, 7], &[1.0, 0.0, 0.0], 324_000);
        let sum_runner_var: f64 = out.runner_placement_var.iter().sum();
        assert!(out.cat_placement_std_var > 100_000.0, "expected sizable placement variance");
        assert!(
            (sum_runner_var - out.cat_placement_std_var).abs() < 1e-2,
            "runner variances ({}) must sum to cat_placement_std_var ({})",
            sum_runner_var,
            out.cat_placement_std_var
        );
        assert!(out.sweep_bonus_var > 0.0, "expected positive sweep bonus variance");
    }

    #[test]
    fn weekly_peak_rewards_upside_variance_at_equal_mean() {
        let mut grid_hi_var: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
        let mut grid_lo_var: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
        for c in 0..5 {
            for s in 0..3 {
                let base = SlotRunnerSummary {
                    style_id: (s + 1) as i32,
                    race_strength: 3700.0,
                    rank_score: 21_500,
                    surf_apt: 7,
                    dist_apt: 7,
                    dist_s_prob: 0.35,
                    st_apt: 7,
                    speed: 1450,
                    wit: 1100,
                    skill_pts: 12_000.0,
                    skill_var: 2_600_000.0,
                    has_concentration: true,
                    extra_penalty_base: 0.0,
                };
                grid_hi_var[c][s] = Some(base);
                grid_lo_var[c][s] = Some(SlotRunnerSummary { skill_var: 200_000.0, ..base });
            }
        }
        let eval_hi = evaluate_team_15_weekly_peak(&grid_hi_var, 21.44, true, false);
        let eval_lo = evaluate_team_15_weekly_peak(&grid_lo_var, 21.44, true, false);

        assert!((eval_hi.avg_total_score - eval_lo.avg_total_score).abs() < 1.0);
        assert!(
            eval_hi.peak_total_score > eval_lo.peak_total_score + 3000.0,
            "hi_peak={} lo_peak={}",
            eval_hi.peak_total_score,
            eval_lo.peak_total_score
        );
        let sum_cats: f64 = eval_hi.cat_peak.iter().sum();
        assert!(
            (sum_cats - eval_hi.peak_total_score).abs() < 5.0,
            "Stein reconciliation mismatch: cats={} vs total={}",
            sum_cats,
            eval_hi.peak_total_score
        );
    }

    #[test]
    fn marginal_rank_value_is_positive_and_sensitive_to_strength() {
        let dominant = compute_marginal_rank_value(315_000, 21.44, 15_500.0, 4500.0);
        let contested = compute_marginal_rank_value(315_000, 21.44, 15_500.0, 3800.0);
        let high_base = compute_marginal_rank_value(315_000, 21.44, 20_000.0, 4050.0);
        let low_base = compute_marginal_rank_value(315_000, 21.44, 10_000.0, 4050.0);
        assert!((0.015..=0.35).contains(&dominant), "dominant={}", dominant);
        assert!((0.015..=0.35).contains(&contested), "contested={}", contested);
        assert!(dominant > contested, "dominant={} should exceed contested={}", dominant, contested);
        assert!(high_base > low_base, "high_base={} should exceed low_base={}", high_base, low_base);
    }

    #[test]
    fn exact_streak_stats_matches_boundary_cases() {
        let (m1, v1, pw1, _) = expected_ticket_win_stats(&[1.0; 5]);
        assert!((m1 - 2.80).abs() < 1e-6 && v1 < 1e-6 && (pw1 - 1.0).abs() < 1e-6, "m1={} v1={} pw1={}", m1, v1, pw1);

        let (m0, v0, pw0, _) = expected_ticket_win_stats(&[0.0; 5]);
        assert!(m0.abs() < 1e-6 && v0 < 1e-6 && pw0.abs() < 1e-6, "m0={} v0={} pw0={}", m0, v0, pw0);

        let (m_mid, v_mid, pw_mid, mv_mid) = expected_ticket_win_stats(&[0.65; 5]);
        assert!(
            m_mid > 0.2 && m_mid < 2.80 && v_mid > 0.05 && pw_mid > 0.65 && pw_mid < 0.85 && mv_mid > 0.1,
            "m_mid={} v_mid={} pw_mid={} mv_mid={}",
            m_mid,
            v_mid,
            pw_mid,
            mv_mid
        );
    }

    #[test]
    fn team_stadium_eval_rate_scales_s_and_b_aptitudes() {
        assert_eq!(effective_team_runner_rating(20_000, 7, 7, 0.0, 7), 20_000);
        assert_eq!(effective_team_runner_rating(20_000, 8, 8, 1.0, 7), 20_808);
        assert_eq!(effective_team_runner_rating(20_000, 6, 7, 0.0, 7), 18_000);
    }

    #[test]
    fn top_opponent_beats_mid_opponent_at_ug4() {
        let mut grid: [[Option<SlotRunnerSummary>; 3]; 5] = [[None; 3]; 5];
        for c in 0..5 {
            for s in 0..3 {
                grid[c][s] = Some(SlotRunnerSummary {
                    style_id: (s + 1) as i32,
                    race_strength: 3720.0,
                    rank_score: 21_600,
                    surf_apt: 7,
                    dist_apt: 7,
                    dist_s_prob: 0.35,
                    st_apt: 7,
                    speed: 1400,
                    wit: 1100,
                    skill_pts: 11_000.0,
                    skill_var: 1_500_000.0,
                    has_concentration: false,
                    extra_penalty_base: 0.0,
                });
            }
        }
        let peak = evaluate_team_15_weekly_peak(&grid, 21.44, true, false);
        assert!(peak.opp_bonus_pct > 168.0, "expected top opponent >168%, got {}", peak.opp_bonus_pct);
    }
}
