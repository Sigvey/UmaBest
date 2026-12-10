use crate::i18n;
use crate::models::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct SkillEvaluation {
    #[allow(dead_code)]
    pub skill_id: i32,
    pub group_id: i32,
    pub is_compatible: bool,
    pub is_green_passive: bool,
    pub is_native_unique: bool,
    pub is_evolved_pink: bool,
    pub is_recovery: bool,
    pub recovery_hp_pct: f64,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum CmpOp {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

impl CmpOp {
    fn eval(self, lhs: i32, rhs: i32) -> bool {
        match self {
            CmpOp::Eq => lhs == rhs,
            CmpOp::Ne => lhs != rhs,
            CmpOp::Ge => lhs >= rhs,
            CmpOp::Le => lhs <= rhs,
            CmpOp::Gt => lhs > rhs,
            CmpOp::Lt => lhs < rhs,
        }
    }
}

struct CondPred<'a> {
    key: &'a str,
    op: CmpOp,
    val: i32,
}

fn parse_predicates(branch: &str) -> Vec<CondPred<'_>> {
    let mut preds = Vec::new();
    for raw in branch.split('&') {
        let tok = raw.trim();
        if tok.is_empty() {
            continue;
        }
        let ops = [
            ("==", CmpOp::Eq),
            ("!=", CmpOp::Ne),
            (">=", CmpOp::Ge),
            ("<=", CmpOp::Le),
            (">", CmpOp::Gt),
            ("<", CmpOp::Lt),
        ];
        for &(sym, op) in &ops {
            if let Some(pos) = tok.find(sym) {
                let key = tok[..pos].trim();
                let rhs = tok[pos + sym.len()..].trim();
                if let Ok(val) = rhs.parse::<i32>() {
                    preds.push(CondPred { key, op, val });
                }
                break;
            }
        }
    }
    preds
}

fn course_distance_type(dist: i32) -> i32 {
    if dist <= 1400 {
        1
    } else if dist <= 1800 {
        2
    } else if dist <= 2400 {
        3
    } else {
        4
    }
}

fn branch_matches_category_and_style(branch: &str, cat_index: usize, style_id: i32) -> bool {
    let target_dist = if cat_index == 4 { 2 } else { (cat_index as i32) + 1 };
    let target_g = if cat_index == 4 { 2 } else { 1 };
    for p in parse_predicates(branch) {
        match p.key {
            "distance_type" => {
                if !p.op.eval(target_dist, p.val) {
                    return false;
                }
            }
            "ground_type" => {
                if !p.op.eval(target_g, p.val) {
                    return false;
                }
            }
            "running_style" => {
                if !p.op.eval(style_id, p.val) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn compatible_branches(sk: &MasterSkill, cat_index: usize, style_id: i32) -> Vec<String> {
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

// Per-style 12-runner rank probability distributions (6 player runners + 6 weak NPCs, normalized to 1.0)
const STYLE_RANK_PMF_EARLY_MID: [[f64; 12]; 4] = [
    // Front (1)
    [0.440, 0.300, 0.140, 0.070, 0.030, 0.015, 0.005, 0.0, 0.0, 0.0, 0.0, 0.0],
    // Pace (2)
    [0.080, 0.240, 0.280, 0.220, 0.110, 0.050, 0.015, 0.005, 0.0, 0.0, 0.0, 0.0],
    // Late (3)
    [0.010, 0.030, 0.080, 0.180, 0.240, 0.210, 0.130, 0.070, 0.030, 0.015, 0.005, 0.0],
    // End (4)
    [0.005, 0.010, 0.030, 0.080, 0.150, 0.220, 0.210, 0.150, 0.085, 0.040, 0.015, 0.005],
];

const STYLE_RANK_PMF_LATE: [[f64; 12]; 4] = [
    // Front (1)
    [0.380, 0.260, 0.160, 0.100, 0.060, 0.030, 0.010, 0.0, 0.0, 0.0, 0.0, 0.0],
    // Pace (2)
    [0.220, 0.260, 0.220, 0.150, 0.090, 0.045, 0.015, 0.0, 0.0, 0.0, 0.0, 0.0],
    // Late (3)
    [0.160, 0.200, 0.220, 0.180, 0.130, 0.070, 0.030, 0.010, 0.0, 0.0, 0.0, 0.0],
    // End (4)
    [0.140, 0.170, 0.190, 0.180, 0.150, 0.100, 0.045, 0.020, 0.005, 0.0, 0.0, 0.0],
];

fn branch_requires_corner(preds: &[CondPred<'_>]) -> bool {
    preds.iter().any(|p| match p.key {
        "all_corner_random" | "corner_random" | "is_finalcorner_random" | "is_finalcorner_laterhalf" => p.val >= 1,
        "is_finalcorner" => p.op == CmpOp::Eq && p.val == 1,
        "corner" => (p.op == CmpOp::Ne && p.val == 0) || (p.op == CmpOp::Eq && p.val >= 1) || (p.op == CmpOp::Ge && p.val >= 1),
        _ => false,
    })
}

fn evaluate_branch_on_course(
    branch: &str,
    course: Option<&CourseSpec>,
    pool: &TrackPoolStats,
    style_id: i32,
    is_debuff: bool,
    _is_green_passive: bool,
) -> (f64, bool, bool) {
    let preds = parse_predicates(branch);
    let mut low_track_flag = false;
    let mut style_risk_flag = false;

    if preds.is_empty() || preds.iter().any(|p| p.key == "always" && p.op == CmpOp::Eq && p.val == 1) {
        return (1.00, false, false);
    }

    let mut prob: f64 = if is_debuff { 0.92 } else { 1.00 };

    if let Some(c) = course {
        // Exact static course checks (AND over all course predicates!)
        for p in &preds {
            let matched = match p.key {
                "distance_type" => p.op.eval(course_distance_type(c.distance), p.val),
                "ground_type" => p.op.eval(c.ground, p.val),
                "rotation" => p.op.eval(c.turn, p.val),
                "is_basis_distance" => p.op.eval(if c.is_standard_dist { 1 } else { 0 }, p.val),
                "track_id" => p.op.eval(c.track_id, p.val),
                "course_distance" => p.op.eval(c.distance, p.val),
                "inout" => p.op.eval(c.inout, p.val),
                "course_id" => p.op.eval(c.course_id, p.val),
                _ => true,
            };
            if !matched {
                return (0.0, true, false);
            }
            if matches!(p.key, "track_id" | "course_distance" | "inout") {
                low_track_flag = true;
            }
        }
        if c.turn == 4 && branch_requires_corner(&preds) {
            return (0.0, true, false);
        }
        // Slope predicates against actual course properties
        for p in &preds {
            if matches!(p.key, "up_slope" | "down_slope" | "slope" | "up_slope_random" | "down_slope_random") && p.val >= 1 {
                if c.turn == 4 {
                    return (0.0, true, false);
                }
                let is_hilly_jra = c.ground == 1 && [10005, 10006, 10007, 10008, 10009].contains(&c.track_id);
                let sp = if c.ground == 2 {
                    0.45
                } else if is_hilly_jra {
                    if p.key == "down_slope" || p.key == "down_slope_random" || (p.key == "slope" && p.val == 2) {
                        0.78
                    } else {
                        0.85
                    }
                } else {
                    0.55
                };
                prob *= sp;
                if sp < 0.60 {
                    low_track_flag = true;
                }
            }
        }
    } else {
        // Fallback aggregate ratios (used when pool.courses is empty in unit tests / no master.mdb)
        for p in &preds {
            match p.key {
                "rotation" => {
                    let r = match p.val {
                        1 => pool.right_ratio,
                        2 => pool.left_ratio,
                        _ => pool.straight_ratio.max(0.15),
                    };
                    let val = if p.op == CmpOp::Ne { 1.0 - r } else { r };
                    prob *= val.clamp(0.05, 0.95);
                    if val < 0.45 {
                        low_track_flag = true;
                    }
                }
                "is_basis_distance" => {
                    let r = if p.val == 1 {
                        pool.standard_dist_ratio
                    } else {
                        1.0 - pool.standard_dist_ratio
                    };
                    prob *= r.clamp(0.05, 0.95);
                    if r < 0.38 {
                        low_track_flag = true;
                    }
                }
                "track_id" => {
                    let r = pool.track_ratios.get(&p.val).copied().unwrap_or(0.08);
                    prob *= r.clamp(0.05, 0.85);
                    low_track_flag = true;
                }
                "up_slope" | "down_slope" | "slope" | "up_slope_random" | "down_slope_random" => {
                    prob *= 0.65;
                }
                _ => {}
            }
        }
    }

    // Dynamic race environment predicates
    let mut has_season = false;
    let mut post_valid = [true; 12];
    let mut has_post = false;
    let mut order_valid = [true; 12];
    let mut has_order = false;
    let mut gc_valid = [true; 4];
    let mut has_gc = false;
    let mut w_valid = [true; 4];
    let mut has_weather = false;
    let mut sit_probs: Vec<f64> = Vec::new();

    for p in &preds {
        match p.key {
            "season" => has_season = true,
            "ground_condition" => {
                has_gc = true;
                for i in 0..4 {
                    if !p.op.eval((i + 1) as i32, p.val) {
                        gc_valid[i] = false;
                    }
                }
            }
            "weather" => {
                has_weather = true;
                for i in 0..4 {
                    if !p.op.eval((i + 1) as i32, p.val) {
                        w_valid[i] = false;
                    }
                }
            }
            "post_number" => {
                has_post = true;
                for g in 0..12 {
                    if !p.op.eval((g + 1) as i32, p.val) {
                        post_valid[g] = false;
                    }
                }
            }
            "order" => {
                has_order = true;
                for r in 0..12 {
                    if !p.op.eval((r + 1) as i32, p.val) {
                        order_valid[r] = false;
                    }
                }
            }
            "order_rate" => {
                has_order = true;
                for r in 0..12 {
                    // Official 12-runner order_rate in %: rank 1..12 maps to floor/round of (r+1)*100/12
                    let pct = (((r + 1) as f64) * 100.0 / 12.0).round() as i32;
                    if !p.op.eval(pct, p.val) {
                        order_valid[r] = false;
                    }
                }
            }
            "blocked_front_continuetime" | "blocked_front" | "is_surrounded" => {
                sit_probs.push(0.42);
            }
            "blocked_side_continuetime" | "blocked_side" | "compete_fight" | "compete_fight_count" => {
                sit_probs.push(0.62);
            }
            "temptation_opponent_count_infront" | "temptation_opponent_count_behind" => {
                sit_probs.push(0.38);
            }
            "temptation" | "temptation_count" => {
                if p.op == CmpOp::Eq && p.val == 0 {
                    sit_probs.push(0.89);
                } else {
                    sit_probs.push(0.45);
                }
            }
            "is_badstart" => {
                if p.op == CmpOp::Eq && p.val == 0 {
                    sit_probs.push(0.80);
                } else {
                    sit_probs.push(0.20);
                }
            }
            "near_count" => {
                sit_probs.push(if p.val >= 3 { 0.84 } else { 0.90 });
            }
            "behind_near_lane_time" | "behind_near_lane_time_set1" | "infront_near_lane_time" => {
                sit_probs.push(0.76);
            }
            "is_behind_in" | "order_rate_out50_continue" => {
                sit_probs.push(0.66);
            }
            "change_order_onetime" => {
                if p.op == CmpOp::Lt && p.val <= 0 {
                    sit_probs.push(if style_id == 1 { 0.72 } else { 0.88 });
                } else {
                    sit_probs.push(0.76);
                }
            }
            "overtake_target" | "is_overtake" => {
                sit_probs.push(0.86);
            }
            "change_order_up_end_after" => {
                sit_probs.push(if p.val >= 2 { 0.76 } else { 0.88 });
            }
            "bashin_diff_behind" | "bashin_diff_infront" => {
                if matches!(p.op, CmpOp::Ge | CmpOp::Gt) && p.val >= 3 {
                    sit_probs.push(0.52);
                } else {
                    sit_probs.push(0.78);
                }
            }
            "distance_diff_top" | "distance_diff_rate" => {
                if p.val <= 10 {
                    sit_probs.push(if style_id <= 2 { 0.88 } else { 0.78 });
                } else {
                    sit_probs.push(0.92);
                }
            }
            "running_style_count_nige_otherself"
            | "running_style_count_senko_otherself"
            | "running_style_count_sashi_otherself"
            | "running_style_count_oikomi_otherself" => {
                sit_probs.push(if p.val <= 1 { 0.92 } else { 0.72 });
            }
            "running_style_count_same_rate" => {
                sit_probs.push(0.65);
            }
            "activate_count_heal" => {
                sit_probs.push(if p.val >= 3 {
                    0.45
                } else if p.val >= 2 {
                    0.72
                } else {
                    0.90
                });
            }
            "activate_count_start" => {
                sit_probs.push(if p.val >= 3 { 0.82 } else { 0.92 });
            }
            "activate_count_middle" => {
                sit_probs.push(if p.val >= 3 { 0.86 } else { 0.94 });
            }
            "activate_count_all" => {
                sit_probs.push(if p.val >= 7 { 0.90 } else { 0.96 });
            }
            "hp_per" => {
                if !(matches!(p.op, CmpOp::Ge | CmpOp::Gt) && p.val <= 20) {
                    sit_probs.push(0.88);
                }
            }
            _ => {}
        }
    }

    if has_season {
        prob *= 0.25;
        low_track_flag = true;
    }
    if has_gc {
        const GC_W: [f64; 4] = [0.68, 0.18, 0.09, 0.05];
        let mut r = 0.0;
        for i in 0..4 {
            if gc_valid[i] {
                r += GC_W[i];
            }
        }
        prob *= r;
        if r < 0.40 {
            low_track_flag = true;
        }
    }
    if has_weather {
        const W_W: [f64; 4] = [0.56, 0.26, 0.14, 0.04];
        let mut r = 0.0;
        for i in 0..4 {
            if w_valid[i] {
                r += W_W[i];
            }
        }
        prob *= r;
        if r < 0.40 {
            low_track_flag = true;
        }
    }
    if has_post {
        let cnt = post_valid.iter().filter(|&&v| v).count() as f64;
        let r = cnt / 12.0;
        prob *= r;
        if r < 0.99 {
            low_track_flag = true;
        }
    }
    if has_order {
        let s_idx = ((style_id - 1).clamp(0, 3)) as usize;
        let width = order_valid.iter().filter(|&&v| v).count();
        if width == 0 {
            return (0.0, low_track_flag, true);
        }
        let is_late_phase = preds.iter().any(|p| {
            (matches!(p.key, "phase" | "phase_random" | "phase_firsthalf_random" | "phase_laterhalf_random") && p.val >= 2)
                || matches!(p.key, "is_finalcorner" | "is_finalcorner_random" | "is_finalcorner_laterhalf" | "is_lastspurt" | "remain_distance")
                || (matches!(p.key, "distance_rate" | "distance_rate_after_random") && p.val >= 50)
        });
        let pmf = if is_late_phase {
            &STYLE_RANK_PMF_LATE[s_idx]
        } else {
            &STYLE_RANK_PMF_EARLY_MID[s_idx]
        };
        let mut p_static = 0.0;
        for r in 0..12 {
            if order_valid[r] {
                p_static += pmf[r];
            }
        }
        // Point-in-time triggers evaluate rank at one instant (no 1.45x drift bonus)
        let is_point_check = preds.iter().any(|p| {
            matches!(
                p.key,
                "phase_random"
                    | "phase_firsthalf_random"
                    | "phase_laterhalf_random"
                    | "corner_random"
                    | "all_corner_random"
                    | "straight_random"
                    | "is_finalcorner_random"
                    | "distance_rate_after_random"
            ) || (p.key == "distance_rate" && p.op == CmpOp::Eq)
        });
        let p_eff = if is_point_check {
            p_static.min(0.96)
        } else if width <= 2 {
            (p_static * 1.18).min(0.88)
        } else if width <= 5 {
            (p_static * 1.10).min(0.94)
        } else {
            (p_static * 1.03).min(0.96)
        };
        prob *= p_eff.max(0.02);
        if p_eff < 0.45 {
            style_risk_flag = true;
        }
    }

    let mut sit_mult = 1.0_f64;
    if !sit_probs.is_empty() {
        sit_probs.sort_by(|a, b| a.total_cmp(b));
        for (i, &sp) in sit_probs.iter().enumerate() {
            let exp = if i == 0 { 1.0 } else if i == 1 { 0.55 } else { 0.40 };
            sit_mult *= sp.powf(exp);
        }
    }
    prob *= sit_mult;

    // Straight/corner/phase random skills with no track/style bottlenecks retain full proc rate
    if !low_track_flag
        && !style_risk_flag
        && sit_mult > 0.99
        && (branch.contains("all_corner_random")
            || branch.contains("straight_random")
            || branch.contains("phase_random")
            || branch.contains("corner_random")
            || branch.contains("is_finalcorner"))
    {
        prob = prob.max(0.96);
    }

    let min_clamp = if course.is_some() { 0.0 } else { 0.05 };
    (prob.clamp(min_clamp, 1.00), low_track_flag, style_risk_flag)
}

fn strip_partition_random_tokens(branch: &str) -> String {
    let mut parts: Vec<&str> = branch
        .split('&')
        .map(str::trim)
        .filter(|tok| {
            !tok.is_empty()
                && !tok.starts_with("corner_random==")
                && !tok.starts_with("straight_random==")
                && !tok.starts_with("phase_random==")
        })
        .collect();
    parts.sort_unstable();
    parts.join("&")
}

fn combine_branches_on_course(
    branches: &[String],
    course: Option<&CourseSpec>,
    pool: &TrackPoolStats,
    style_id: i32,
    is_debuff: bool,
    is_green_passive: bool,
) -> (f64, bool, bool) {
    if branches.is_empty() {
        return (0.0, false, false);
    }
    if branches.len() == 1 {
        return evaluate_branch_on_course(&branches[0], course, pool, style_id, is_debuff, is_green_passive);
    }
    // Check if all branches are mutually-exclusive random segments (e.g. corner_random==1@2@3@4)
    let first_core = strip_partition_random_tokens(&branches[0]);
    let all_same_core = branches.iter().all(|b| {
        (b.contains("corner_random==") || b.contains("straight_random==") || b.contains("phase_random=="))
            && strip_partition_random_tokens(b) == first_core
    });
    if all_same_core {
        let mut best_p = 0.0_f64;
        let mut low_t = false;
        let mut st_r = false;
        for b in branches {
            let (p, lt, sr) = evaluate_branch_on_course(b, course, pool, style_id, is_debuff, is_green_passive);
            if p > best_p {
                best_p = p;
                low_t = lt;
                st_r = sr;
            }
        }
        return (best_p, low_t, st_r);
    }

    // Independent OR-branches (e.g., order==1@... @ order==2&is_overtake==1)
    let mut fail_prod = 1.0_f64;
    let mut best_p = 0.0_f64;
    let mut best_low_t = false;
    let mut best_st_r = false;
    for b in branches {
        let (p, lt, sr) = evaluate_branch_on_course(b, course, pool, style_id, is_debuff, is_green_passive);
        fail_prod *= (1.0 - p).clamp(0.0, 1.0);
        if p > best_p {
            best_p = p;
            best_low_t = lt;
            best_st_r = sr;
        }
    }
    let combined = (1.0 - fail_prod).clamp(0.0, 1.00);
    (combined, best_low_t, best_st_r)
}

fn evaluate_skill_condition_across_pool(
    branches: &[String],
    pool: &TrackPoolStats,
    style_id: i32,
    is_debuff: bool,
    is_green_passive: bool,
) -> (f64, bool, bool) {
    if pool.courses.is_empty() {
        return combine_branches_on_course(branches, None, pool, style_id, is_debuff, is_green_passive);
    }
    let n = pool.courses.len() as f64;
    let mut sum_p = 0.0_f64;
    let mut nonzero_cnt = 0_usize;
    let mut st_r_votes = 0_usize;
    for c in &pool.courses {
        let (p, _lt, sr) = combine_branches_on_course(branches, Some(c), pool, style_id, is_debuff, is_green_passive);
        if p > 1e-6 {
            sum_p += p;
            nonzero_cnt += 1;
        }
        if sr {
            st_r_votes += 1;
        }
    }
    let avg_p = sum_p / n;
    let low_track = (nonzero_cnt as f64) / n < 0.72 || avg_p < 0.50;
    let style_risk = nonzero_cnt > 0 && st_r_votes * 2 >= nonzero_cnt;
    (avg_p, low_track, style_risk)
}

fn compute_physics_race_perf(sk: &MasterSkill, avg_dist: f64, branches: &[String]) -> f64 {
    let cond_all = if branches.is_empty() {
        format!("{}&{}", sk.condition_1, sk.condition_2)
    } else {
        branches.join("&")
    };
    let is_late = cond_all.contains("phase>=2")
        || cond_all.contains("phase==2")
        || cond_all.contains("phase_random==2")
        || cond_all.contains("phase_laterhalf")
        || cond_all.contains("is_finalcorner")
        || cond_all.contains("lastspurt")
        || cond_all.contains("remaining_distance")
        || cond_all.contains("distance_rate>=60")
        || cond_all.contains("distance_rate>=65")
        || cond_all.contains("distance_rate>=70");
    let is_early = !is_late
        && (cond_all.contains("phase==0")
            || cond_all.contains("phase_random==0")
            || cond_all.contains("distance_rate<=25")
            || cond_all.contains("distance_rate<=30"));

    let dist_scale = (avg_dist.clamp(1000.0, 3600.0)) / 1000.0;
    let slots = [
        (sk.ability_type_1_1, sk.float_ability_value_1_1, sk.target_type_1_1, sk.float_ability_time_1),
        (sk.ability_type_1_2, sk.float_ability_value_1_2, sk.target_type_1_2, sk.float_ability_time_1),
        (sk.ability_type_1_3, sk.float_ability_value_1_3, sk.target_type_1_3, sk.float_ability_time_1),
        (sk.ability_type_2_1, sk.float_ability_value_2_1, sk.target_type_2_1, sk.float_ability_time_2),
    ];

    let mut perf = 0.0_f64;
    let mut any_ability = false;
    for &(at, fv, tt, raw_time) in &slots {
        if at <= 0 {
            continue;
        }
        any_ability = true;
        let t_sec = if raw_time > 0 {
            (raw_time as f64 / 10000.0) * dist_scale
        } else {
            3.0
        };
        let is_self = is_self_target(tt);
        match at {
            // Target Speed
            27 | 21 | 22 if is_self && fv > 0 => {
                let phase_w = if is_late {
                    1.15
                } else if is_early {
                    0.72
                } else {
                    0.95
                };
                perf += (fv as f64 / 1000.0) * (t_sec.clamp(1.2, 9.5) / 3.0).powf(0.85) * 34.0 * phase_w;
            }
            // Acceleration (late-race accel dominates; mid-race accel is nearly wasted)
            31 if is_self && fv > 0 => {
                let phase_w = if is_late {
                    1.55
                } else if is_early {
                    0.80
                } else {
                    0.22
                };
                perf += (fv as f64 / 1000.0) * (t_sec.clamp(1.2, 7.5) / 3.0).powf(0.75) * 32.0 * phase_w;
            }
            // HP Recovery (small race-perf tiebreak; actual survival value comes from recovery_hp_pct)
            9 if is_self && fv > 0 => {
                perf += 25.0 * (fv as f64 / 550.0);
            }
            // Green stat passives
            1..=5 if is_self && fv > 0 => {
                let delta = fv as f64 / 10000.0;
                let w = match at {
                    1 => 1.45,
                    2 => 1.00,
                    3 => 1.15,
                    4 => 0.70,
                    _ => 0.85,
                };
                perf += delta * w;
            }
            // Lane Movement
            28 if is_self => {
                perf += 45.0;
            }
            // Start Delay Reduction (Focus / Concentration)
            10 if is_self => {
                perf += 55.0;
            }
            // Debuffs / Vision
            13 | 8 | 21 | 22 | 27 | 31 | 9 => {
                if !is_self && fv != 0 {
                    perf += 40.0;
                } else if at == 8 {
                    perf += 15.0;
                }
            }
            _ => {}
        }
    }

    if !any_ability {
        return 70.0;
    }
    perf.clamp(18.0, 480.0)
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

    res.group_id = sk.group_id;
    res.base_sp_cost = sk.base_sp_cost;
    res.total_sp_cost = sk.total_sp_cost;
    let wit_rate = wit_activation_rate(wit);

    let abilities = [
        (sk.ability_type_1_1, sk.float_ability_value_1_1, sk.target_type_1_1),
        (sk.ability_type_1_2, sk.float_ability_value_1_2, sk.target_type_1_2),
        (sk.ability_type_1_3, sk.float_ability_value_1_3, sk.target_type_1_3),
        (sk.ability_type_2_1, sk.float_ability_value_2_1, sk.target_type_2_1),
    ];

    let rec_hp: f64 = abilities
        .iter()
        .filter(|&&(at, fv, tt)| at == 9 && fv > 0 && is_self_target(tt))
        .map(|&(_, fv, _)| (fv as f64) / 10000.0)
        .sum();
    res.recovery_hp_pct = rec_hp;
    res.is_recovery = rec_hp > 0.0;
    res.is_concentration = abilities.iter().any(|&(at, _, _)| at == 10);
    res.is_debuff = (30000..=39999).contains(&sk.icon_id)
        || abilities.iter().any(|&(at, fv, tt)| at == 13 || (!is_self_target(tt) && fv != 0));

    let pool = &master.track_pools[cat_index.min(4)];
    let avg_dist = if pool.avg_distance > 100.0 {
        pool.avg_distance
    } else {
        match cat_index {
            0 => 1200.0,
            1 | 4 => 1650.0,
            2 => 2100.0,
            _ => 2900.0,
        }
    };

    let is_green = sk.skill_category == 5 || (10000..20000).contains(&sk.icon_id);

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
    } else if (900000..1000000).contains(&skill_id) {
        res.is_green_passive = is_green;
        res.wit_prob = if is_green { 1.0 } else { wit_rate };
        res.base_trigger_pts = 500.0;
    } else if sk.rarity >= 6 {
        res.is_evolved_pink = true;
        res.is_gold_or_evolved = true;
        res.is_green_passive = is_green;
        res.wit_prob = if is_green { 1.0 } else { wit_rate };
        res.base_trigger_pts = 1200.0;
    } else if sk.rarity == 2 {
        res.is_gold_or_evolved = true;
        res.is_green_passive = is_green;
        res.wit_prob = if is_green { 1.0 } else { wit_rate };
        res.base_trigger_pts = 1200.0;
    } else if is_green {
        res.is_green_passive = true;
        res.wit_prob = 1.0;
        res.base_trigger_pts = 500.0;
    } else {
        res.wit_prob = wit_rate;
        res.base_trigger_pts = 500.0;
    }

    res.race_perf_bonus = compute_physics_race_perf(sk, avg_dist, &branches);
    res.is_sp_trap = sk.rarity == 1 && sk.group_rate >= 2 && sk.total_sp_cost > sk.base_sp_cost && sk.base_sp_cost > 0;

    let (best_cond, any_low_track, any_style_risk) =
        evaluate_skill_condition_across_pool(&branches, pool, style_id, res.is_debuff, res.is_green_passive);

    if !pool.courses.is_empty() && best_cond < 0.01 {
        res.is_compatible = false;
        return res;
    }
    res.is_compatible = true;

    let min_cond = if pool.courses.is_empty() { 0.05 } else { 0.01 };
    res.condition_prob = best_cond.clamp(min_cond, 1.00);
    res.effective_proc_prob = (res.condition_prob * res.wit_prob).clamp(min_cond * 0.20, 1.00);
    res.reliability = res.effective_proc_prob;

    let mut survival_bonus = 0.0;
    if res.is_recovery && (cat_index == 2 || cat_index == 3) {
        survival_bonus = if cat_index == 3 {
            (rec_hp * 4800.0).clamp(60.0, 320.0)
        } else {
            (rec_hp * 2600.0).clamp(35.0, 180.0)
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

fn hint_level_discount(lv: f64) -> f64 {
    let x = lv.clamp(0.0, 5.0);
    if x <= 3.0 {
        x * 0.10
    } else {
        0.30 + (x - 3.0) * 0.05
    }
}

/// Probability a specific hint skill from `msc` is received at least once in career.
pub fn skill_hint_hit_prob(n_hints: usize, hint_freq: f64) -> f64 {
    let n = n_hints.max(1) as f64;
    let lambda = 1.55 * (1.0 + hint_freq.max(0.0) / 100.0) / n;
    (1.0 - (-lambda).exp()).clamp(0.05, 0.95)
}

/// Total career probability that `skill_id` drops at least once from hints across `deck_cards`.
pub fn deck_hint_availability_prob(master: &MasterData, skill_id: i32, deck_cards: &[(i32, f64, f64)]) -> f64 {
    let mut lambda_total = 0.0_f64;
    for &(sc_id, _hint_levels, hint_freq) in deck_cards {
        let Some(msc) = master.support_cards.get(&sc_id) else {
            continue;
        };
        if !msc.hint_skill_ids.contains(&skill_id) {
            continue;
        }
        let n_hints = msc.hint_skill_ids.len().max(1) as f64;
        lambda_total += 1.55 * (1.0 + hint_freq.max(0.0) / 100.0) / n_hints;
    }
    if lambda_total <= 1e-9 {
        return 0.0;
    }
    (1.0 - (-lambda_total).exp()).clamp(0.10, 0.96)
}

fn single_step_hint_discount(master: &MasterData, skill_id: i32, deck_cards: &[(i32, f64, f64)]) -> f64 {
    let mut lambda_total = 0.0_f64;
    let mut weighted_lv = 0.0_f64;
    for &(sc_id, hint_levels, hint_freq) in deck_cards {
        let Some(msc) = master.support_cards.get(&sc_id) else {
            continue;
        };
        if !msc.hint_skill_ids.contains(&skill_id) {
            continue;
        }
        let n_hints = msc.hint_skill_ids.len().max(1) as f64;
        let r_c = 1.55 * (1.0 + hint_freq.max(0.0) / 100.0) / n_hints;
        let lv_hit = (1.0 + hint_levels).clamp(1.0, 5.0);
        lambda_total += r_c;
        weighted_lv += r_c * lv_hit;
    }
    if lambda_total <= 1e-9 {
        return 0.0;
    }
    let avg_lv = weighted_lv / lambda_total;
    let p0 = (-lambda_total).exp();
    let p1 = lambda_total * p0;
    let p2plus = (1.0 - p0 - p1).max(0.0);
    (p1 * hint_level_discount(avg_lv) + p2plus * hint_level_discount((avg_lv * 2.0).min(5.0))).clamp(0.0, 0.40)
}

/// Computes expected effective SP cost for a skill accounting for Poisson hint pool dilution
/// (`hint_freq / N_hints`) across all cards in `deck_cards = [(support_card_id, hint_levels, hint_freq)]`.
pub fn expected_skill_sp_cost(
    master: &MasterData,
    ev: &SkillEvaluation,
    source_is_event: bool,
    source_is_awakening: bool,
    source_is_parent_unique: bool,
    deck_cards: &[(i32, f64, f64)],
) -> i32 {
    if ev.is_native_unique {
        return 0;
    }
    let total_raw = if ev.total_sp_cost > 0 {
        ev.total_sp_cost as f64
    } else if ev.is_gold_or_evolved {
        340.0
    } else {
        160.0
    };
    if source_is_parent_unique {
        return (total_raw * 0.80).round().max(50.0) as i32;
    }

    let lookup_id = master.evolved_base_gold_id.get(&ev.skill_id).copied().unwrap_or(ev.skill_id);
    let prereq_id = master.skills.get(&lookup_id).map(|s| s.prereq_skill_id).unwrap_or(0);
    let base_raw = master
        .skills
        .get(&lookup_id)
        .map(|s| s.base_sp_cost)
        .filter(|&c| c > 0)
        .unwrap_or(ev.base_sp_cost.max(ev.total_sp_cost));

    let own_hint_disc = single_step_hint_discount(master, lookup_id, deck_cards);
    let own_disc = if source_is_event {
        0.15_f64.max(own_hint_disc)
    } else if source_is_awakening {
        own_hint_disc
    } else {
        own_hint_disc
    }
    .clamp(0.0, 0.40);

    if prereq_id > 0 && total_raw > (base_raw as f64) {
        let prereq_raw = total_raw - (base_raw as f64);
        let prereq_disc = single_step_hint_discount(master, prereq_id, deck_cards);
        let eff = prereq_raw * (1.0 - prereq_disc) + (base_raw as f64) * (1.0 - own_disc);
        eff.round().max(50.0) as i32
    } else {
        (total_raw * (1.0 - own_disc)).round().max(50.0) as i32
    }
}

#[derive(Clone)]
pub struct MckpCandidate {
    pub ev: SkillEvaluation,
    pub group_id: i32,
    pub eff_sp_cost: i32,
    pub value: f64,
}

pub fn canonical_skill_group_id(master: &MasterData, skill_id: i32) -> i32 {
    if let Some(&gold_id) = master.evolved_base_gold_id.get(&skill_id) {
        if let Some(g) = master.skills.get(&gold_id).map(|s| s.group_id).filter(|&g| g > 0) {
            return g;
        }
    }
    if let Some(g) = master.skills.get(&skill_id).map(|s| s.group_id).filter(|&g| g > 0) {
        return g;
    }
    -skill_id
}

/// Exact 0-1 Multiple-Choice Knapsack DP over skill groups.
/// Picks at most one option per `group_id` maximizing total `value` within `usable_sp`.
pub fn solve_mckp_skills(
    master: &MasterData,
    candidates: &[MckpCandidate],
    usable_sp: i32,
    sp_step: i32,
) -> Vec<SkillEvaluation> {
    let mut selected: Vec<SkillEvaluation> = Vec::new();
    let mut occupied_groups: HashMap<i32, bool> = HashMap::new();

    for c in candidates {
        if c.ev.is_native_unique {
            let gid = if c.group_id > 0 {
                c.group_id
            } else {
                canonical_skill_group_id(master, c.ev.skill_id)
            };
            occupied_groups.insert(gid, true);
            selected.push(c.ev.clone());
        }
    }

    let mut groups: HashMap<i32, Vec<MckpCandidate>> = HashMap::new();
    for c in candidates {
        if c.ev.is_native_unique || c.ev.is_sp_trap || c.eff_sp_cost <= 0 || c.value <= 0.0 {
            continue;
        }
        let gid = if c.group_id > 0 {
            c.group_id
        } else {
            canonical_skill_group_id(master, c.ev.skill_id)
        };
        if occupied_groups.contains_key(&gid) {
            continue;
        }
        groups.entry(gid).or_default().push(c.clone());
    }

    let step = sp_step.max(5);
    let cap = (usable_sp.max(0) / step).clamp(0, 450) as usize;
    if cap == 0 || groups.is_empty() {
        return selected;
    }

    // Deduplicate same-cost / dominated options inside each group (Pareto frontier)
    let mut group_list: Vec<Vec<MckpCandidate>> = Vec::with_capacity(groups.len());
    for (_, mut opts) in groups {
        opts.sort_by(|a, b| {
            a.eff_sp_cost
                .cmp(&b.eff_sp_cost)
                .then_with(|| b.value.total_cmp(&a.value))
        });
        let mut pareto: Vec<MckpCandidate> = Vec::with_capacity(opts.len());
        let mut best_v = f64::NEG_INFINITY;
        for o in opts {
            if o.eff_sp_cost > usable_sp {
                continue;
            }
            if o.value > best_v + 1e-6 {
                best_v = o.value;
                pareto.push(o);
            }
        }
        if !pareto.is_empty() {
            group_list.push(pareto);
        }
    }

    let n_groups = group_list.len();
    if n_groups == 0 {
        return selected;
    }

    let mut dp = vec![0.0_f64; cap + 1];
    let mut choices: Vec<Vec<i16>> = vec![vec![-1_i16; cap + 1]; n_groups];

    for (g_idx, grp) in group_list.iter().enumerate() {
        let mut next_dp = dp.clone();
        for w in 0..=cap {
            for (k_idx, opt) in grp.iter().enumerate() {
                let cw = ((opt.eff_sp_cost + step - 1) / step) as usize;
                if cw <= w {
                    let cand_v = dp[w - cw] + opt.value;
                    if cand_v > next_dp[w] + 1e-9 {
                        next_dp[w] = cand_v;
                        choices[g_idx][w] = k_idx as i16;
                    }
                }
            }
        }
        dp = next_dp;
    }

    // Backtrack optimal set
    let mut w = cap;
    for g_idx in (0..n_groups).rev() {
        let k = choices[g_idx][w];
        if k >= 0 {
            let chosen = &group_list[g_idx][k as usize];
            let cw = ((chosen.eff_sp_cost + step - 1) / step) as usize;
            w = w.saturating_sub(cw);
            selected.push(chosen.ev.clone());
        }
    }

    selected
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
        assert!((rec.recovery_hp_pct - 0.055).abs() < 1e-6);

        let conc = evaluate_skill(&master, 100201111, 0, 1, 1000, 3, 1);
        assert!(conc.is_concentration);
        assert!(conc.is_evolved_pink);

        let trap = evaluate_skill(&master, 200011, 0, 1, 1000, 3, 1);
        assert!(trap.is_sp_trap);
        assert_eq!(trap.value_tier, "C");

        master.skills.insert(
            200012,
            MasterSkill {
                skill_id: 200012,
                rarity: 2,
                group_id: 20001,
                skill_category: 5,
                icon_id: 10012,
                condition_1: "always==1".to_string(),
                ..Default::default()
            },
        );
        let gold_green = evaluate_skill(&master, 200012, 0, 1, 500, 3, 1);
        assert!(gold_green.is_green_passive);
        assert!((gold_green.wit_prob - 1.0).abs() < 1e-6);
        assert!((gold_green.base_trigger_pts - 1200.0).abs() < 1e-6);
    }

    #[test]
    fn course_pool_joint_conditions_and_straight_exclusion() {
        let mut master = MasterData::default();
        master.track_pools[0] = TrackPoolStats {
            total_courses: 3,
            right_ratio: 2.0 / 3.0,
            left_ratio: 0.0,
            straight_ratio: 1.0 / 3.0,
            standard_dist_ratio: 2.0 / 3.0,
            avg_distance: 1200.0,
            courses: vec![
                CourseSpec { course_id: 1, track_id: 10001, distance: 1200, ground: 1, turn: 1, is_standard_dist: true, ..Default::default() },
                CourseSpec { course_id: 2, track_id: 10003, distance: 1000, ground: 1, turn: 4, is_standard_dist: false, ..Default::default() },
                CourseSpec { course_id: 3, track_id: 10008, distance: 1400, ground: 1, turn: 1, is_standard_dist: false, ..Default::default() },
            ],
            ..Default::default()
        };
        // Compound condition: only course_id=1 is BOTH rotation==1 AND is_basis_distance==1 (1/3 = 0.333, vs naive product 4/9)
        master.skills.insert(
            9001,
            MasterSkill {
                skill_id: 9001,
                rarity: 1,
                skill_category: 5,
                icon_id: 10011,
                condition_1: "rotation==1&is_basis_distance==1".to_string(),
                ability_type_1_1: 1,
                float_ability_value_1_1: 400000,
                target_type_1_1: 1,
                ..Default::default()
            },
        );
        // Corner skill: triggers 0 on turn==4 straight course, so ~2/3 of 0.92 -> ~0.613
        master.skills.insert(
            9002,
            MasterSkill {
                skill_id: 9002,
                rarity: 2,
                condition_1: "all_corner_random==1".to_string(),
                ability_type_1_1: 27,
                float_ability_value_1_1: 3500,
                float_ability_time_1: 30000,
                target_type_1_1: 1,
                ..Default::default()
            },
        );
        // Tight mid-race late-pack window order_rate>=65&order_rate<=70: much better for Late(3) than Front(1)
        master.skills.insert(
            9003,
            MasterSkill {
                skill_id: 9003,
                rarity: 1,
                condition_1: "phase==1&order_rate>=65&order_rate<=70".to_string(),
                ability_type_1_1: 31,
                float_ability_value_1_1: 3000,
                float_ability_time_1: 30000,
                target_type_1_1: 1,
                ..Default::default()
            },
        );

        let ev_joint = evaluate_skill(&master, 9001, 0, 1, 1000, 3, 1);
        assert!((ev_joint.condition_prob - 1.0 / 3.0).abs() < 0.03, "got {}", ev_joint.condition_prob);

        let ev_corner = evaluate_skill(&master, 9002, 0, 1, 1000, 3, 1);
        assert!(ev_corner.condition_prob > 0.55 && ev_corner.condition_prob < 0.68, "got {}", ev_corner.condition_prob);

        let ev_front = evaluate_skill(&master, 9003, 0, 1, 1000, 3, 1);
        let ev_late = evaluate_skill(&master, 9003, 0, 3, 1000, 3, 1);
        assert!(ev_late.condition_prob > ev_front.condition_prob * 3.0, "late={} front={}", ev_late.condition_prob, ev_front.condition_prob);
    }

    #[test]
    fn physics_race_perf_distinguishes_late_vs_mid_accel() {
        let mut master = MasterData::default();
        master.skills.insert(
            9010,
            MasterSkill {
                skill_id: 9010,
                rarity: 2,
                condition_1: "phase>=2&order>=4".to_string(),
                ability_type_1_1: 31,
                float_ability_value_1_1: 4000,
                float_ability_time_1: 30000,
                target_type_1_1: 1,
                ..Default::default()
            },
        );
        master.skills.insert(
            9011,
            MasterSkill {
                skill_id: 9011,
                rarity: 2,
                condition_1: "phase==1&order>=4".to_string(),
                ability_type_1_1: 31,
                float_ability_value_1_1: 4000,
                float_ability_time_1: 30000,
                target_type_1_1: 1,
                ..Default::default()
            },
        );
        let late_acc = evaluate_skill(&master, 9010, 2, 3, 1000, 3, 1);
        let mid_acc = evaluate_skill(&master, 9011, 2, 3, 1000, 3, 1);
        assert!(
            late_acc.race_perf_bonus > mid_acc.race_perf_bonus * 3.0,
            "late={} mid={}",
            late_acc.race_perf_bonus,
            mid_acc.race_perf_bonus
        );
    }

    #[test]
    fn mckp_beats_greedy_and_enforces_group_exclusivity() {
        let master = MasterData::default();
        let mk_ev = |skill_id: i32, group_id: i32| SkillEvaluation {
            skill_id,
            group_id,
            is_compatible: true,
            ..Default::default()
        };
        // Budget = 300 SP.
        // Skill A (group 1, Gold): cost 300, value 900 (density 3.0 -> greedy picks A and stops at 900!)
        // Skill B (group 1, White prereq): cost 120, value 420 (density 3.5, mutually exclusive with A)
        // Skill C (group 2): cost 180, value 610 (density 3.39)
        // Optimal MCKP = B + C = 120 + 180 = 300 SP, total value = 1030 > 900!
        // Plus Skill D (group 3): cost 200, value 500
        let cands = vec![
            MckpCandidate { ev: mk_ev(101, 1), group_id: 1, eff_sp_cost: 300, value: 900.0 },
            MckpCandidate { ev: mk_ev(102, 1), group_id: 1, eff_sp_cost: 120, value: 420.0 },
            MckpCandidate { ev: mk_ev(201, 2), group_id: 2, eff_sp_cost: 180, value: 610.0 },
            MckpCandidate { ev: mk_ev(301, 3), group_id: 3, eff_sp_cost: 200, value: 500.0 },
        ];
        let picked = solve_mckp_skills(&master, &cands, 300, 10);
        let ids: Vec<i32> = picked.iter().map(|s| s.skill_id).collect();
        assert!(ids.contains(&102) && ids.contains(&201), "expected B+C (1030 > 900), got {:?}", ids);
        assert!(!ids.contains(&101), "cannot pick both Gold and White in group 1: {:?}", ids);
    }

    #[test]
    fn hint_pool_dilution_prefers_tight_pool() {
        let mut master = MasterData::default();
        master.support_cards.insert(
            30950,
            MasterSupportCard {
                support_card_id: 30950,
                hint_skill_ids: vec![5001, 5002, 5003, 5004],
                ..Default::default()
            },
        );
        master.support_cards.insert(
            30951,
            MasterSupportCard {
                support_card_id: 30951,
                hint_skill_ids: (5001..=5015).collect(),
                ..Default::default()
            },
        );
        master.skills.insert(
            5001,
            MasterSkill {
                skill_id: 5001,
                rarity: 1,
                base_sp_cost: 160,
                total_sp_cost: 160,
                ..Default::default()
            },
        );
        let ev = evaluate_skill(&master, 5001, 0, 1, 1000, 3, 1);
        let cost_tight = expected_skill_sp_cost(&master, &ev, false, false, false, &[(30950, 3.0, 50.0)]);
        let cost_diluted = expected_skill_sp_cost(&master, &ev, false, false, false, &[(30951, 0.0, 0.0)]);
        assert!(
            cost_tight + 15 < cost_diluted,
            "tight pool cost={} should be meaningfully cheaper than diluted cost={}",
            cost_tight,
            cost_diluted
        );
    }

    #[test]
    fn unhandled_situational_predicates_reduce_condition_prob() {
        let mut master = MasterData::default();
        let preds = [
            (9101, "blocked_front_continuetime>=1"),
            (9102, "is_surrounded==1"),
            (9103, "is_badstart==0"),
            (9104, "temptation_opponent_count_infront>=1"),
        ];
        for (id, cond) in preds {
            master.skills.insert(
                id,
                MasterSkill {
                    skill_id: id,
                    rarity: 1,
                    condition_1: cond.to_string(),
                    ..Default::default()
                },
            );
        }
        assert!(evaluate_skill(&master, 9101, 1, 2, 1000, 3, 1).condition_prob < 0.55);
        assert!(evaluate_skill(&master, 9102, 1, 2, 1000, 3, 1).condition_prob < 0.55);
        let good_start = evaluate_skill(&master, 9103, 1, 2, 1000, 3, 1).condition_prob;
        assert!(good_start > 0.70 && good_start < 0.90, "good_start={}", good_start);
        assert!(evaluate_skill(&master, 9104, 1, 2, 1000, 3, 1).condition_prob < 0.50);
    }

    #[test]
    fn late_race_rank_pmf_shifts_late_surgers_into_top_six() {
        let mut master = MasterData::default();
        master.skills.insert(
            9201,
            MasterSkill {
                skill_id: 9201,
                rarity: 1,
                condition_1: "phase>=2&order_rate<=50".to_string(),
                ..Default::default()
            },
        );
        master.skills.insert(
            9202,
            MasterSkill {
                skill_id: 9202,
                rarity: 1,
                condition_1: "phase==1&order_rate<=50".to_string(),
                ..Default::default()
            },
        );
        let p_late_phase = evaluate_skill(&master, 9201, 2, 3, 1000, 3, 1).condition_prob;
        let p_mid_phase = evaluate_skill(&master, 9202, 2, 3, 1000, 3, 1).condition_prob;
        assert!(
            p_late_phase > p_mid_phase + 0.15,
            "late={} mid={}",
            p_late_phase,
            p_mid_phase
        );
    }
}
