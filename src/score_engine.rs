use crate::models::*;
use crate::skill_eval::{wit_activation_rate, SkillEvaluation};
use std::collections::HashMap;

pub const DEFAULT_OPPONENT_BONUS_PCT: f64 = 15.0;
pub const DEFAULT_WIN_STREAK_PCT: f64 = 2.8;
pub const TOP_OPPONENT_RATING_FACTOR: f64 = 1.04;
pub const AVG_OPPONENT_RATING_FACTOR: f64 = 1.01;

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
        let gv = master.skills.get(&se.skill_id).map(|s| s.grade_value).unwrap_or(0);
        let base_gv = if gv > 0 {
            gv as f64
        } else if se.is_gold_or_evolved {
            508.0
        } else {
            217.0
        };
        total += (base_gv * 1.10).round() as i32;
    }
    total
}

#[allow(clippy::too_many_arguments)]
pub fn compute_runner_race_strength(
    cat_index: usize,
    surf_apt: i32,
    dist_apt: i32,
    st_apt: i32,
    spd: i32,
    sta: i32,
    pow: i32,
    gut: i32,
    wit: i32,
    rec_reduction: f64,
    race_perf: f64,
) -> f64 {
    let req_sta = match cat_index {
        3 => 1180.0,
        2 => 900.0,
        0 => 460.0,
        _ => 580.0,
    };
    let guts_sta_relief = ((gut as f64) - 500.0).max(0.0) * 0.12;
    let effective_req_sta = (req_sta - rec_reduction - guts_sta_relief).max(360.0);
    let mut sta_ratio = ((sta as f64) / effective_req_sta).clamp(0.42, 1.03);
    if sta_ratio < 1.0 {
        sta_ratio = sta_ratio.powf(1.55);
    }

    let surf_mult = if surf_apt >= 7 { 1.0 } else if surf_apt == 6 { 0.85 } else if surf_apt == 5 { 0.72 } else { 0.56 };
    let dist_mult = if dist_apt >= 8 { 1.06 } else if dist_apt == 7 { 1.0 } else if dist_apt == 6 { 0.86 } else { 0.72 };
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
    pub runner_std_time_pts: [f64; 3],
    pub p_win: f64,
    pub sweep_bonus_base: f64,
}

/// Exact 224-state Plackett-Luce 12-runner category model.
/// Guarantees sum(P(1st)) <= 1.0 and max total placement pts <= 25,000.
pub fn score_category_race(
    runner_strengths: &[f64],
    runner_dist_apts: &[i32],
    opp_team_rating: i32,
) -> CategoryRaceOutcome {
    let n_yours = runner_strengths.len().min(3);
    let mut out = CategoryRaceOutcome::default();
    if n_yours == 0 {
        return out;
    }

    let avg_opp_rating = (opp_team_rating as f64) / 15.0;
    let opp_strength = 1600.0 + avg_opp_rating * 0.1065;
    let npc_strength = opp_strength * 0.80;
    let temp = 260.0_f64;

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

    let full_mask = (1_usize << n_yours) - 1;
    // dp[mask][opp_left][npc_left]
    let mut dp = [[[0.0_f64; 7]; 4]; 8];
    dp[full_mask][3][6] = 1.0;

    let mut pos_prob = [[0.0_f64; 12]; 3];
    let mut p_123 = 0.0_f64;
    let mut p_top5_all = 0.0_f64;
    let mut p_12 = 0.0_f64;

    for rank in 0..12_usize {
        if rank == 2 {
            // Check top-2 occupied exclusively by our runners (for 3k bonus if not 1-2-3 / top-5)
            for opp_l in 0..=3 {
                for npc_l in 0..=6 {
                    for mask in 0..8_usize {
                        if full_mask.count_ones() - (mask.count_ones()) == 2 && dp[mask][opp_l][npc_l] > 0.0 {
                            // 2 of ours already finished 1st & 2nd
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
        for mask in 0..8_usize {
            for opp_l in 0..=3_usize {
                for npc_l in 0..=6_usize {
                    let cur = dp[mask][opp_l][npc_l];
                    if cur <= 1e-12 {
                        continue;
                    }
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
                            let tr = cur * (w_y[i] / total_w);
                            pos_prob[i][rank] += tr;
                            next_dp[mask ^ (1 << i)][opp_l][npc_l] += tr;
                        }
                    }
                    if opp_l > 0 {
                        let tr = cur * ((opp_l as f64) * w_opp / total_w);
                        next_dp[mask][opp_l - 1][npc_l] += tr;
                    }
                    if npc_l > 0 {
                        let tr = cur * ((npc_l as f64) * w_npc / total_w);
                        next_dp[mask][opp_l][npc_l - 1] += tr;
                    }
                }
            }
        }
        dp = next_dp;
    }

    let std_time_by_rank: [f64; 12] = [1480.0, 1280.0, 1100.0, 940.0, 800.0, 680.0, 560.0, 460.0, 380.0, 320.0, 260.0, 220.0];
    let mut p_win = 0.0;
    for i in 0..n_yours {
        p_win += pos_prob[i][0];
        let mut pl_pts = 0.0;
        let mut st_pts = 0.0;
        for r in 0..12 {
            pl_pts += pos_prob[i][r] * PLACEMENT_PTS_TABLE[r];
            st_pts += pos_prob[i][r] * std_time_by_rank[r];
        }
        let s_bonus = if runner_dist_apts.get(i).copied().unwrap_or(7) >= 8 { 1.06 } else { 1.0 };
        out.runner_placement_pts[i] = pl_pts.round();
        out.runner_std_time_pts[i] = (st_pts * s_bonus).clamp(200.0, 1750.0).round();
    }

    let p_top5_only = (p_top5_all - p_123).max(0.0);
    let p_12_only = (p_12 - p_top5_all).max(0.0);
    out.p_win = p_win.clamp(0.0, 0.99);
    out.sweep_bonus_base = (5000.0 * p_123 + 4000.0 * p_top5_only + 3000.0 * p_12_only).round();
    out
}

pub fn expected_streak_bonus_pct(p_wins: &[f64]) -> f64 {
    // Official team_stadium_score_bonus: 1st win = 0%, 2nd = +2%, 3rd = +3%, 4th = +4%, 5th = +5%
    let mut prev = 1.0_f64;
    let streak_bonuses = [0.0, 2.0, 3.0, 4.0, 5.0];
    let mut sum = 0.0_f64;
    for (idx, &pw) in p_wins.iter().take(5).enumerate() {
        prev *= pw.clamp(0.0, 1.0);
        sum += prev * streak_bonuses[idx];
    }
    ((sum / 5.0) * 100.0).round() / 100.0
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

    let raw_strength = compute_runner_race_strength(
        cat_index, surf_apt, dist_apt, st_apt, spd, sta, pow, gut, wit, rec_reduction, race_perf,
    );

    // Baseline single-runner field expectation (calibrated around Class 6 field ~3900)
    let norm = ((raw_strength - 2200.0) / 2300.0).clamp(0.0, 1.0);
    let placement_pts = 2800.0 + norm.powf(1.08) * 5200.0;
    bd.placement_pts = placement_pts.round();

    let style_mult = if st_apt >= 7 { 1.0 } else if st_apt == 6 { 0.90 } else { 0.78 };
    // Realistic Good Positioning probability against 12-runner TT field (~48%..64%)
    let mut pos_prob = (0.46 + (eff_stat(wit) / 1400.0) * 0.12 + (eff_stat(spd) / 1600.0) * 0.06) * style_mult;
    if has_style_clash {
        pos_prob *= 0.50;
    }
    bd.good_positioning_pts = (2000.0 * pos_prob.clamp(0.18, 0.70)).round();

    let std_time = (450.0 + norm * 980.0) * if dist_apt >= 8 { 1.06 } else { 1.0 };
    let wit_rate = wit_activation_rate(wit);
    let (p_good_start, p_late_start) = if has_concentration {
        (0.42 + 0.36 * wit_rate, 0.12 * (1.0 - 0.85 * wit_rate))
    } else {
        (0.42, 0.12)
    };
    let p_rushed = rushed_probability(wit);
    let start_calm = (1000.0 * p_good_start - 500.0 * p_late_start - 100.0 * p_rushed).clamp(50.0, 950.0);
    bd.start_and_time_pts = (std_time + start_calm).round();

    let base_total = bd.placement_pts + bd.skill_activation_pts + bd.good_positioning_pts + bd.start_and_time_pts;
    bd.base_total_pts = base_total.round();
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
    let style_mult = if st_apt >= 7 { 1.0 } else if st_apt == 6 { 0.90 } else { 0.78 };
    let mut pos_prob = (0.46 + (eff_stat(wit) / 1400.0) * 0.12 + (eff_stat(spd) / 1600.0) * 0.06) * style_mult;
    if has_style_clash {
        pos_prob *= 0.50;
    }
    bd.good_positioning_pts = (2000.0 * pos_prob.clamp(0.18, 0.70)).round();

    let wit_rate = wit_activation_rate(wit);
    let (p_good_start, p_late_start) = if has_concentration {
        (0.42 + 0.36 * wit_rate, 0.12 * (1.0 - 0.85 * wit_rate))
    } else {
        (0.42, 0.12)
    };
    let p_rushed = rushed_probability(wit);
    let start_calm = (1000.0 * p_good_start - 500.0 * p_late_start - 100.0 * p_rushed).clamp(50.0, 950.0);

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
        let bd_non_ace = compute_runner_score(0, 1, 7, 7, 7, 1400, 550, 1100, 650, 1100, &[], true, false, false, 1.35, 0.0, 0.0);
        let bd_ace = compute_runner_score(0, 1, 7, 7, 7, 1400, 550, 1100, 650, 1100, &[], true, false, true, 1.35, 0.0, 0.0);
        let expected_ace_total = (bd_ace.base_total_pts * 1.45).round();
        assert_eq!(bd_non_ace.base_total_pts, bd_ace.base_total_pts);
        assert!((bd_ace.multiplied_total_pts - expected_ace_total).abs() <= 1.0);
    }

    #[test]
    fn rushed_formula_and_12runner_plackett_luce_conservation() {
        let rp = rushed_probability(1000);
        assert!((rp - 0.104).abs() < 0.015, "expected ~10.4% rushed at 1000 Wit, got {}", rp);

        let res = score_category_race(&[4100.0, 3950.0, 3850.0], &[8, 7, 7], 324_000);
        let sum_place: f64 = res.runner_placement_pts.iter().sum();
        assert!(res.p_win > 0.0 && res.p_win <= 1.0);
        assert!(sum_place <= 25000.0, "3 runners cannot exceed 1st+2nd+3rd=25000, got {}", sum_place);
        assert!(sum_place >= 14000.0, "expected solid placement pts, got {}", sum_place);
    }

    #[test]
    fn opponent_bonus_and_rank_estimator_match_ug4() {
        let opp_pct = compute_opponent_bonus_pct_scaled(324_337, TOP_OPPONENT_RATING_FACTOR);
        assert!((opp_pct - 168.7).abs() <= 2.5, "expected ~168.7%, got {}", opp_pct);

        let master = MasterData::default();
        assert_eq!(master.resolve_team_rank(324_337), "UG4");
    }
}
