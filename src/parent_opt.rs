use crate::affinity::{affinity_badge, AffinityCalculator};
use crate::i18n;
use crate::models::*;
use std::collections::HashMap;

pub fn get_pink_surface_factor_name(cat_index: usize) -> &'static str {
    if cat_index == 4 { "Dirt" } else { "Turf" }
}

pub fn get_pink_surface_group_id(cat_index: usize) -> i32 {
    if cat_index == 4 { 12 } else { 11 }
}

pub fn get_pink_distance_factor_name(cat_index: usize) -> &'static str {
    match cat_index {
        0 => "Sprint",
        1 | 4 => "Mile",
        2 => "Medium",
        _ => "Long",
    }
}

pub fn get_pink_distance_group_id(cat_index: usize) -> i32 {
    match cat_index {
        0 => 31,
        1 | 4 => 32,
        2 => 33,
        _ => 34,
    }
}

pub fn upgrade_steps_from_stars(stars: i32) -> i32 {
    if stars <= 0 {
        0
    } else {
        (1 + (stars - 1) / 3).min(4)
    }
}

/// Official Umamusume April Year 2 & Year 3 Inspiration Distance S probability.
pub fn compute_distance_s_probability(base_dist_apt: i32, total_dist_pink_stars: i32, combined_affinity: i32) -> f64 {
    if base_dist_apt >= 8 {
        return 1.0;
    }
    let stars = total_dist_pink_stars.clamp(0, 18);
    if stars == 0 {
        return 0.0;
    }
    let n3 = stars / 3;
    let rem = stars % 3;
    let rem_base = match rem {
        2 => 0.03,
        1 => 0.01,
        _ => 0.0,
    };
    let aff_mult = 1.0 + (combined_affinity.max(0) as f64) / 100.0;
    let p_hit_3 = (0.05 * aff_mult).clamp(0.0, 0.65);
    let p_hit_rem = (rem_base * aff_mult).clamp(0.0, 0.65);
    let p_miss = (1.0 - p_hit_3).powi(n3) * (1.0 - p_hit_rem);
    let p_upgrade_once = (1.0 - p_miss).clamp(0.0, 0.99);

    let start_apt = (base_dist_apt + upgrade_steps_from_stars(stars)).min(7);
    if start_apt >= 7 {
        (1.0 - p_miss * p_miss).clamp(0.0, 0.99)
    } else if start_apt == 6 {
        (p_upgrade_once * p_upgrade_once).clamp(0.0, 0.99)
    } else {
        0.0
    }
}

pub fn extract_pink_stars_from_tags(tags: &[String], target_name: &str) -> i32 {
    let target_low = target_name.to_lowercase();
    let mut best = 0_i32;
    for t in tags {
        if t.to_lowercase().contains(&target_low) {
            best += count_stars_from_tags(std::slice::from_ref(t));
        }
    }
    best
}

pub fn estimate_parent_pair_dist_s_prob(
    trainee: &MasterCard,
    parents: &ParentPairPlan,
    cat_index: usize,
) -> (f64, i32) {
    let dist_name = get_pink_distance_factor_name(cat_index);
    let base_dist = trainee.get_distance_aptitude(cat_index);
    let p1_dist = parents
        .parent_1
        .as_ref()
        .map(|p| extract_pink_stars_from_tags(&p.pink_tags, dist_name))
        .unwrap_or(0);
    let p1_aff = parents.parent_1.as_ref().map(|p| p.affinity_to_trainee).unwrap_or(55);

    if let Some(p2) = &parents.selected_rental_parent_2 {
        let c_dist_id = count_pink_group_stars(&p2.pink_spark_ids, get_pink_distance_group_id(cat_index));
        let p2_dist = if c_dist_id > 0 {
            c_dist_id
        } else {
            extract_pink_stars_from_tags(&p2.pink_tags, dist_name)
        };
        let aff = if p2.combined_affinity > 0 { p2.combined_affinity } else { p1_aff + 75 };
        let p_s = compute_distance_s_probability(base_dist, p1_dist + p2_dist, aff);
        (p_s, aff)
    } else {
        // Planned build before user fetches specific uma.moe rental: assume typical 6★ rental parent
        let est_aff = p1_aff + 80;
        let p_s = compute_distance_s_probability(base_dist, p1_dist + 6, est_aff);
        (p_s, est_aff)
    }
}

pub fn required_stars_for_aptitude(current_rank: i32, target_rank: i32) -> i32 {
    if current_rank >= target_rank {
        return 0;
    }
    let diff = (target_rank - current_rank).min(4);
    1 + 3 * (diff - 1)
}

#[allow(clippy::too_many_arguments)]
pub fn build_parent_plan(
    master: &MasterData,
    affinity: &mut AffinityCalculator,
    trainee: &MasterCard,
    account: &AccountData,
    cat_index: usize,
    style_id: i32,
    selected_local_p1_id: i64,
    cached_rental_candidates: Option<&[UmaMoeCandidate]>,
    selected_rental_key: Option<&str>,
) -> ParentPairPlan {
    let mut plan = ParentPairPlan::default();
    let surf_name = get_pink_surface_factor_name(cat_index);
    let dist_name = get_pink_distance_factor_name(cat_index);
    let surf_apt = trainee.get_surface_aptitude(cat_index);
    let dist_apt = trainee.get_distance_aptitude(cat_index);
    let need_surf_stars = required_stars_for_aptitude(surf_apt, 7);
    let need_dist_stars = required_stars_for_aptitude(dist_apt, 7);

    let mut ranked_p1: Vec<(f64, LocalParentOption)> = Vec::new();
    let mut vet_by_id: HashMap<i64, &TrainedChara> = HashMap::new();

    for v in &account.veterans {
        vet_by_id.insert(v.trained_chara_id, v);
        if v.chara_id == trainee.chara_id {
            continue;
        }
        let aff = affinity.compute_single_branch_affinity(trainee.chara_id, v);
        let surf_stars = v.lineage_pink_stars.get(surf_name).copied().unwrap_or(0);
        let dist_stars = v.lineage_pink_stars.get(dist_name).copied().unwrap_or(0);
        let blue_stars = v.blue_stars_total;
        let spd_sta_pow = v.lineage_blue_stars.get("Speed").copied().unwrap_or(0)
            + v.lineage_blue_stars.get("Stamina").copied().unwrap_or(0)
            + v.lineage_blue_stars.get("Power").copied().unwrap_or(0)
            + v.lineage_blue_stars.get("Wit").copied().unwrap_or(0);

        let white_quality = white_factor_quality_for_veteran(v, cat_index, style_id);

        let mut sc = (aff as f64) * 0.8 + (blue_stars as f64) * 9.0 + (spd_sta_pow as f64) * 3.5 + white_quality;
        if need_surf_stars > 0 {
            sc += (need_surf_stars.min(surf_stars) as f64) * 28.0;
        } else {
            sc += (surf_stars as f64) * 4.0;
        }
        if need_dist_stars > 0 {
            sc += (need_dist_stars.min(dist_stars) as f64) * 24.0;
        } else {
            sc += (dist_stars as f64) * 10.0;
        }
        ranked_p1.push((sc, build_local_option(v, aff, sc)));
    }
    ranked_p1.sort_by(|a, b| b.0.total_cmp(&a.0));

    for (_, opt) in ranked_p1.iter().take(6) {
        plan.top_local_parent_1.push(opt.clone());
    }

    if selected_local_p1_id > 0 {
        if let Some((_, found)) = ranked_p1.iter().find(|(_, opt)| opt.trained_chara_id == selected_local_p1_id) {
            plan.parent_1 = Some(found.clone());
        }
    }
    if plan.parent_1.is_none() && !plan.top_local_parent_1.is_empty() {
        plan.parent_1 = Some(plan.top_local_parent_1[0].clone());
    }

    let p1_vet = plan.parent_1.as_ref().and_then(|p| vet_by_id.get(&p.trained_chara_id).copied());
    plan.ideal_parent_2 = build_ideal_blueprint(master, affinity, trainee, p1_vet, cat_index, style_id);

    let mut merged_by_acc: HashMap<String, UmaMoeCandidate> = HashMap::new();
    for ff in &account.following_friends {
        if ff.parent_chara_id <= 0 {
            continue;
        }
        let fc = from_following_friend(ff);
        merged_by_acc.insert(fc.account_id.clone(), fc);
    }

    let mut uma_moe_only_count = 0;
    if let Some(cached) = cached_rental_candidates {
        for item in cached {
            let mut uc = item.clone();
            if let Ok(aid) = uc.account_id.parse::<i64>() {
                if account.friend_by_id.contains_key(&aid) {
                    uc.is_following_friend = true;
                    uc.source_label = i18n::t("parent.src_friend_umamoe");
                }
            }
            if uc.source_label.is_empty() {
                uc.source_label = i18n::t("parent.src_umamoe");
            }
            merged_by_acc.insert(uc.account_id.clone(), uc);
            uma_moe_only_count += 1;
        }
    }

    if !merged_by_acc.is_empty() {
        let mut scored: Vec<UmaMoeCandidate> = Vec::new();
        for mut c in merged_by_acc.into_values() {
            if c.main_chara_id == trainee.chara_id {
                continue;
            }
            if let Some(v1) = p1_vet {
                if c.main_chara_id == v1.chara_id {
                    continue;
                }
            }
            let mut comb_aff = affinity.compute_full_lineage_affinity(trainee.chara_id, p1_vet, Some(&c));
            if c.api_affinity_score > comb_aff {
                comb_aff = c.api_affinity_score;
            }
            c.combined_affinity = comb_aff;
            c.affinity_symbol = affinity_badge(comb_aff).to_string();

            let p1_blue = p1_vet.map(|v| v.blue_stars_total).unwrap_or(0);
            let c_blue = count_stars_from_tags(&c.blue_tags);
            c.combined_blue_stars = p1_blue + c_blue;
            let p1_surf = p1_vet.and_then(|v| v.lineage_pink_stars.get(surf_name).copied()).unwrap_or(0);
            let p1_dist = p1_vet.and_then(|v| v.lineage_pink_stars.get(dist_name).copied()).unwrap_or(0);
            let c_surf = count_pink_group_stars(&c.pink_spark_ids, get_pink_surface_group_id(cat_index));
            let c_dist = count_pink_group_stars(&c.pink_spark_ids, get_pink_distance_group_id(cat_index));
            c.target_pink_stars = if need_surf_stars > 0 { c_surf } else { 0 } + c_dist;
            c.combined_pink_stars = p1_surf + c_surf + p1_dist + c_dist;

            let p_dist_s = compute_distance_s_probability(dist_apt, p1_dist + c_dist, comb_aff);
            let c_white_qual = white_tags_quality(&c.white_tags, c.white_count, cat_index, style_id);
            let mut cs = (comb_aff as f64) * 1.1
                + c_white_qual * 4.2
                + (c.win_count as f64) * 2.5
                + (c_blue as f64) * 14.0
                + p_dist_s * 240.0;
            if need_surf_stars > 0 {
                let rem_s = (need_surf_stars - p1_surf).max(0);
                cs += (rem_s.min(c_surf) as f64) * 35.0;
            }
            if need_dist_stars > 0 {
                let rem_d = (need_dist_stars - p1_dist).max(0);
                cs += (rem_d.min(c_dist) as f64) * 30.0;
            }
            if comb_aff >= 151 {
                cs += 45.0;
            }
            if (0..1000).contains(&c.follower_num) {
                cs += 15.0;
            }
            if c.is_following_friend {
                cs += 22.0;
            }
            c.combined_score = (cs * 10.0).round() / 10.0;
            c.match_summary = format!(
                "{} · Affinity {} ({}) · {}★ {} · White {}",
                c.source_label, c.combined_affinity, c.affinity_symbol, c_dist, dist_name, c.white_count
            );
            scored.push(c);
        }
        scored.sort_by(|a, b| b.combined_score.total_cmp(&a.combined_score));
        plan.uma_moe_candidates = scored.into_iter().take(15).collect();

        if let Some(key) = selected_rental_key {
            if let Some(found) = plan.uma_moe_candidates.iter().find(|c| c.candidate_key == key) {
                plan.selected_rental_parent_2 = Some(found.clone());
            }
        }
        if plan.selected_rental_parent_2.is_none() && !plan.uma_moe_candidates.is_empty() {
            plan.selected_rental_parent_2 = Some(plan.uma_moe_candidates[0].clone());
        }
        let friend_shown = plan.uma_moe_candidates.iter().filter(|c| c.is_following_friend).count();
        plan.search_status = if uma_moe_only_count > 0 {
            i18n::tf(
                "parent.status_found",
                &[
                    &plan.uma_moe_candidates.len().to_string(),
                    &friend_shown.to_string(),
                    &uma_moe_only_count.to_string(),
                ],
            )
        } else {
            i18n::tf("parent.status_friends_only", &[&friend_shown.to_string()])
        };
    } else {
        plan.search_status = i18n::t("parent.status_waiting");
    }

    let (est_p_s, _) = estimate_parent_pair_dist_s_prob(trainee, &plan, cat_index);
    plan.dist_s_prob_pct = (est_p_s * 100.0).round() as i32;

    plan
}

fn from_following_friend(ff: &FollowingFriend) -> UmaMoeCandidate {
    let mut c = UmaMoeCandidate {
        account_id: ff.viewer_id.to_string(),
        trainer_name: ff.name.clone(),
        follower_num: -1,
        last_updated: ff.last_login_time.clone(),
        main_card_id: ff.parent_card_id,
        main_chara_id: ff.parent_chara_id,
        main_name: ff.parent_name.clone(),
        parent_rank: ff.parent_rank_score,
        is_following_friend: true,
        ..Default::default()
    };
    if ff.is_enriched_from_uma_moe {
        c.candidate_key = format!("friend:{}:{}:full", ff.viewer_id, ff.parent_card_id);
        c.source_label = i18n::t("parent.src_friend_full");
        c.left_card_id = ff.left_card_id;
        c.left_chara_id = ff.left_chara_id;
        c.left_name = ff.left_name.clone();
        c.right_card_id = ff.right_card_id;
        c.right_chara_id = ff.right_chara_id;
        c.right_name = ff.right_name.clone();
        c.win_count = ff.lineage_win_count;
        c.white_count = ff.lineage_white_count;
        c.blue_spark_ids = ff.lineage_blue_spark_ids.clone();
        c.pink_spark_ids = ff.lineage_pink_spark_ids.clone();
        c.blue_tags = ff.lineage_blue_tags.clone();
        c.pink_tags = ff.lineage_pink_tags.clone();
        c.green_tags = ff.parent_green_tags.clone();
        c.white_tags = ff.parent_white_tags.clone();
        c.main_win_saddles = ff.main_win_saddles.clone();
        c.left_win_saddles = ff.left_win_saddles.clone();
        c.right_win_saddles = ff.right_win_saddles.clone();
    } else {
        c.candidate_key = format!("friend:{}:{}", ff.viewer_id, ff.parent_card_id);
        c.source_label = i18n::t("parent.src_friend_main");
        c.white_count = ff.parent_white_count;
        c.blue_tags = ff.parent_blue_tags.clone();
        c.pink_tags = ff.parent_pink_tags.clone();
        c.green_tags = ff.parent_green_tags.clone();
        c.white_tags = ff.parent_white_tags.clone();
        for pf in &ff.parent_factors {
            if pf.factor_type == 1 {
                c.blue_spark_ids.push(pf.group_id * 100 + pf.stars);
            } else if pf.factor_type == 2 {
                c.pink_spark_ids.push(pf.group_id * 100 + pf.stars);
            }
        }
    }
    c
}

fn build_ideal_blueprint(
    master: &MasterData,
    affinity: &mut AffinityCalculator,
    trainee: &MasterCard,
    p1_vet: Option<&TrainedChara>,
    cat_index: usize,
    style_id: i32,
) -> IdealRentalBlueprint {
    let mut bp = IdealRentalBlueprint::default();
    let surf_name = get_pink_surface_factor_name(cat_index);
    let dist_name = get_pink_distance_factor_name(cat_index);
    let surf_apt = trainee.get_surface_aptitude(cat_index);
    let dist_apt = trainee.get_distance_aptitude(cat_index);

    let p1_surf = p1_vet.and_then(|v| v.lineage_pink_stars.get(surf_name).copied()).unwrap_or(0);
    let p1_dist = p1_vet.and_then(|v| v.lineage_pink_stars.get(dist_name).copied()).unwrap_or(0);
    let need_surf = (required_stars_for_aptitude(surf_apt, 7) - p1_surf).max(0);
    let need_dist = (required_stars_for_aptitude(dist_apt, 7) - p1_dist).max(0);

    if need_surf > 0 {
        bp.needed_pink_name = surf_name.to_string();
        bp.needed_pink_stars = need_surf.clamp(3, 9);
        bp.secondary_pink_name = dist_name.to_string();
        bp.note = i18n::tf(
            "parent.bp_need_surf",
            &[surf_name, &bp.needed_pink_stars.to_string(), &p1_surf.to_string()],
        );
    } else if need_dist > 0 {
        bp.needed_pink_name = dist_name.to_string();
        bp.needed_pink_stars = need_dist.clamp(3, 9);
        bp.secondary_pink_name = surf_name.to_string();
        bp.note = i18n::tf("parent.bp_need_dist", &[dist_name, &bp.needed_pink_stars.to_string()]);
    } else {
        bp.needed_pink_name = dist_name.to_string();
        bp.needed_pink_stars = 6;
        bp.secondary_pink_name = style_name_en(style_id).to_string();
        bp.note = i18n::tf("parent.bp_upgrade_s", &[dist_name]);
    }

    bp.needed_blue_priority = match cat_index {
        3 => i18n::t("parent.blue_long"),
        2 => "Stamina 6-9★ / Speed 6-9★".to_string(),
        _ => i18n::t("parent.blue_default"),
    };

    let p1_chara = p1_vet.map(|v| v.chara_id).unwrap_or(0);
    let top_charas = affinity.get_top_affinity_charas(trainee.chara_id, p1_chara, 5);
    bp.recommended_parent_chars = top_charas.iter().map(|&id| master.get_chara_name(id)).collect();
    bp.recommended_parent_chara_ids = top_charas;

    let mut uql = format!("{} >= {}", bp.needed_pink_name, bp.needed_pink_stars);
    if cat_index == 3 {
        uql.push_str("; Stamina >= 6");
    } else if cat_index == 2 {
        uql.push_str("; (Stamina + Power + Speed) >= 7");
    } else {
        uql.push_str("; (Power + Speed + Stamina) >= 7");
    }
    uql.push_str("; Wins >= 10");
    bp.uql_query = uql;
    bp.uma_moe_url = "https://uma.moe/inheritance".to_string();
    bp
}

fn build_local_option(v: &TrainedChara, aff: i32, sc: f64) -> LocalParentOption {
    let blue_tags: Vec<String> = v.lineage_blue_stars.iter().map(|(k, val)| format!("{} {}★", k, val)).collect();
    let pink_tags: Vec<String> = v.lineage_pink_stars.iter().map(|(k, val)| format!("{} {}★", k, val)).collect();
    let white_tags: Vec<String> = v
        .factors
        .iter()
        .filter(|f| f.factor_type >= 4)
        .take(6)
        .map(|f| format!("{} {}★", f.name, f.stars))
        .collect();
    let summary = format!("{} ({} pts) · Aff {} · {}", v.name, v.rank_score, aff, blue_tags.join(", "));
    LocalParentOption {
        trained_chara_id: v.trained_chara_id,
        card_id: v.card_id,
        chara_id: v.chara_id,
        name: v.name.clone(),
        rank_score: v.rank_score,
        affinity_to_trainee: aff,
        score: (sc * 10.0).round() / 10.0,
        blue_tags,
        pink_tags,
        white_tags,
        summary,
    }
}

fn count_pink_group_stars(pink_ids: &[i32], group_prefix: i32) -> i32 {
    pink_ids
        .iter()
        .filter(|&&id| id / 100 == group_prefix)
        .map(|&id| id % 100)
        .max()
        .unwrap_or(0)
}

pub fn count_stars_from_tags(tags: &[String]) -> i32 {
    let mut total = 0;
    for t in tags {
        if let Some(idx) = t.find('★') {
            if let Some(sp) = t[..idx].rfind(' ') {
                if let Ok(val) = t[sp + 1..idx].parse::<i32>() {
                    total += val;
                }
            }
        }
    }
    total
}

fn white_tag_relevance(tag_lower: &str, cat_index: usize, style_id: i32) -> f64 {
    if tag_lower.contains("ura")
        || tag_lower.contains("unity")
        || tag_lower.contains("grand")
        || tag_lower.contains("aoharu")
        || tag_lower.contains("mant")
        || tag_lower.contains("masters")
        || tag_lower.contains("trackblazer")
        || tag_lower.contains("corner")
        || tag_lower.contains("straightaway")
        || tag_lower.contains("focus")
        || tag_lower.contains("concentration")
        || tag_lower.contains("tail held")
        || tag_lower.contains("ramp up")
    {
        return 1.35;
    }
    if style_id == 1 && tag_lower.contains("groundwork") {
        return 1.5;
    }
    let wrong_dist = (cat_index != 0 && tag_lower.contains("sprint"))
        || (cat_index != 1 && cat_index != 4 && tag_lower.contains("mile"))
        || (cat_index != 2 && tag_lower.contains("medium"))
        || (cat_index != 3 && tag_lower.contains("long"));
    let wrong_style = (style_id != 1 && tag_lower.contains("front runner"))
        || (style_id != 2 && tag_lower.contains("pace chaser"))
        || (style_id != 3 && tag_lower.contains("late surger"))
        || (style_id != 4 && tag_lower.contains("end closer"));
    if wrong_dist || wrong_style {
        0.25
    } else {
        1.0
    }
}

fn white_factor_quality_for_veteran(v: &TrainedChara, cat_index: usize, style_id: i32) -> f64 {
    let mut q = 0.0;
    for f in &v.factors {
        if f.factor_type >= 4 {
            let rel = white_tag_relevance(&f.name.to_lowercase(), cat_index, style_id);
            q += (f.stars as f64) * 1.4 * rel;
        }
    }
    if q == 0.0 {
        (v.white_stars_total as f64) * 1.2
    } else {
        q
    }
}

fn white_tags_quality(tags: &[String], white_count: i32, cat_index: usize, style_id: i32) -> f64 {
    if tags.is_empty() {
        return white_count as f64;
    }
    let mut weighted = 0.0;
    for t in tags {
        let low = t.to_lowercase();
        let rel = white_tag_relevance(&low, cat_index, style_id);
        let stars = count_stars_from_tags(std::slice::from_ref(t)).max(1) as f64;
        weighted += rel * (0.7 + stars * 0.25);
    }
    let rem = (white_count - tags.len() as i32).max(0) as f64;
    weighted + rem * 0.85
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_s_probability_scales_with_affinity_and_pink_stars() {
        let p_mid = compute_distance_s_probability(7, 12, 150);
        assert!(p_mid > 0.58 && p_mid < 0.74, "expected ~0.656 at 12* Aff 150, got {}", p_mid);

        let p_aff_hi = compute_distance_s_probability(7, 12, 180);
        let p_aff_lo = compute_distance_s_probability(7, 12, 60);
        assert!(p_aff_hi > p_mid && p_mid > p_aff_lo, "hi={} mid={} lo={}", p_aff_hi, p_mid, p_aff_lo);

        let p_3 = compute_distance_s_probability(7, 3, 150);
        assert!(p_mid > p_3 * 2.0, "12* ({}) should strongly exceed 3* ({})", p_mid, p_3);

        // Base C (5) with 2* upgrades only to B at Turn 0, so needs two procs for S
        let p_c_2 = compute_distance_s_probability(5, 2, 150);
        let p_a_2 = compute_distance_s_probability(7, 2, 150);
        assert!(p_a_2 > p_c_2 * 3.0, "base A ({}) vs base C ({})", p_a_2, p_c_2);
    }
}
