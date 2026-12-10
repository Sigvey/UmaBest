use crate::i18n;
use crate::models::*;
use chrono::{Local, NaiveDateTime};
use std::collections::{HashMap, HashSet};

pub fn analyze_friends(account: &AccountData, plan: &mut TeamTrialsPlan) {
    plan.friend_audit.clear();
    let mut sum = FriendAuditSummary::default();
    if account.following_friends.is_empty() {
        plan.friend_audit_summary = sum;
        return;
    }

    sum.total_following = account.following_friends.len() as i32;
    sum.last_checked_time = account.friend_last_checked_time.clone();

    let mut ref_time = Local::now().naive_local();
    if !account.friend_last_checked_time.is_empty() {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(&account.friend_last_checked_time, "%Y-%m-%d %H:%M:%S") {
            if parsed > ref_time {
                ref_time = parsed;
            }
        }
    }

    let mut borrow_card_slots: HashMap<i32, Vec<String>> = HashMap::new();
    let mut friend_parent_slots: HashMap<String, Vec<String>> = HashMap::new();
    for cp in &plan.categories {
        for rp in &cp.runners {
            let slot_desc = format!("{}: {}", cp.category_name_ru, rp.name);
            if let Some(bc) = &rp.deck.borrow_card {
                borrow_card_slots.entry(bc.support_card_id).or_default().push(slot_desc.clone());
            }
            let mut rank = 0;
            for cand in rp.parents.uma_moe_candidates.iter().take(5) {
                if !cand.is_following_friend {
                    continue;
                }
                rank += 1;
                if rank <= 3 {
                    friend_parent_slots
                        .entry(cand.account_id.clone())
                        .or_default()
                        .push(i18n::tf("parent.slot_rank_suffix", &[&slot_desc, &rank.to_string()]));
                }
            }
        }
    }

    let mut entries: Vec<FriendAuditEntry> = Vec::new();
    let mut by_support_group: HashMap<String, Vec<usize>> = HashMap::new();

    for ff in &account.following_friends {
        let mut e = FriendAuditEntry {
            viewer_id: ff.viewer_id,
            name: ff.name.clone(),
            friend_state: ff.friend_state,
            friend_state_label: if ff.friend_state == 3 {
                i18n::t("friend.state_mutual")
            } else {
                i18n::t("friend.state_following")
            },
            last_login_time: ff.last_login_time.clone(),
            support_card_id: ff.support_card_id,
            support_card_name: if ff.support_card_name.is_empty() {
                format!("Support #{}", ff.support_card_id)
            } else {
                ff.support_card_name.clone()
            },
            support_type: ff.support_type_name.clone(),
            support_rarity: ff.support_rarity_label.clone(),
            support_lb: ff.support_limit_break,
            ..Default::default()
        };
        if ff.friend_state == 3 {
            sum.mutual_count += 1;
        }
        if !ff.last_login_time.is_empty() {
            if let Ok(login_dt) = NaiveDateTime::parse_from_str(&ff.last_login_time, "%Y-%m-%d %H:%M:%S") {
                e.days_since_login = (ref_time - login_dt).num_days().max(0) as i32;
            }
        }

        let owned = account.owned_support_by_id.get(&ff.support_card_id);
        let user_owns_same_or_better = owned.is_some_and(|o| o.limit_break >= ff.support_limit_break);
        e.user_owns_same_or_better = user_owns_same_or_better;

        let used_borrow_slots = borrow_card_slots.get(&ff.support_card_id);
        let is_plan_borrow = used_borrow_slots.is_some() && ff.support_limit_break >= 4;

        let mut sup_util = 0.0;
        if ff.support_card_id <= 0 {
            e.support_note = i18n::t("friend.sup_none");
        } else if user_owns_same_or_better {
            e.support_note = i18n::tf("friend.sup_owned", &[&owned.unwrap().limit_break.to_string()]);
        } else if ff.support_rarity_label == "R"
            || (ff.support_rarity_label == "SR" && ff.support_limit_break < 4)
            || ff.support_limit_break < 3
        {
            sup_util = 8.0;
            e.support_note = i18n::tf("friend.sup_low_lb", &[&e.support_rarity, &ff.support_limit_break.to_string()]);
        } else {
            sup_util = ff.support_score * 0.45;
            if ff.support_limit_break == 4 && ff.support_rarity_label == "SSR" {
                sup_util += 22.0;
            }
            if is_plan_borrow {
                let slots = used_borrow_slots.unwrap();
                sup_util += 65.0;
                e.support_note = i18n::tf("friend.sup_needed", &[&slots.len().to_string()]);
                for s in slots {
                    e.used_in_slots.push(i18n::tf("friend.used_deck", &[s]));
                }
            } else {
                let own_lbl = owned
                    .map(|o| format!("LB{}", o.limit_break))
                    .unwrap_or_else(|| i18n::t("friend.owned_none"));
                e.support_note = i18n::tf("friend.sup_rare_missing", &[&own_lbl]);
            }
        }
        e.support_utility_score = (sup_util * 10.0).round() / 10.0;

        e.is_enriched = ff.is_enriched_from_uma_moe;
        if ff.is_enriched_from_uma_moe {
            sum.enriched_count += 1;
        }
        e.parent_name = if ff.parent_name.is_empty() {
            i18n::t("friend.parent_none_data")
        } else {
            ff.parent_name.clone()
        };
        e.parent_blue_tags = if ff.is_enriched_from_uma_moe && !ff.lineage_blue_tags.is_empty() {
            ff.lineage_blue_tags.clone()
        } else {
            ff.parent_blue_tags.clone()
        };
        e.parent_pink_tags = if ff.is_enriched_from_uma_moe && !ff.lineage_pink_tags.is_empty() {
            ff.lineage_pink_tags.clone()
        } else {
            ff.parent_pink_tags.clone()
        };
        e.parent_white_count = if ff.is_enriched_from_uma_moe {
            ff.lineage_white_count
        } else {
            ff.parent_white_count
        };

        let blue_stars = ff.parent_blue_stars;
        let max_single_blue = ff.parent_blue_map.values().copied().max().unwrap_or(0);
        let main_pink = ff.parent_pink_stars;

        let mut par_util = (blue_stars as f64) * 10.0 + (main_pink as f64) * 8.0 + (e.parent_white_count as f64) * 2.2;
        if max_single_blue >= 3 {
            par_util += 18.0;
        }
        let p_slots = friend_parent_slots.get(&ff.viewer_id.to_string());
        if let Some(ps) = p_slots {
            par_util += 40.0 + (ps.len() as f64) * 8.0;
            for s in ps.iter().take(4) {
                e.used_in_slots.push(s.clone());
            }
        }

        if ff.parent_card_id <= 0 {
            e.parent_note = i18n::t("friend.parent_not_set");
            par_util = 0.0;
        } else if p_slots.is_some_and(|ps| !ps.is_empty()) {
            e.parent_note = i18n::tf("friend.parent_fits", &[&p_slots.unwrap().len().to_string()]);
        } else if max_single_blue >= 3 && e.parent_white_count >= 4 {
            e.parent_note = i18n::tf("friend.parent_good_main", &[&e.parent_white_count.to_string()]);
        } else if blue_stars <= 1 && e.parent_white_count < 3 {
            e.parent_note = i18n::t("friend.parent_weak");
        } else {
            e.parent_note = i18n::tf(
                "friend.parent_summary",
                &[&blue_stars.to_string(), &main_pink.to_string(), &e.parent_white_count.to_string()],
            );
        }

        e.parent_utility_score = (par_util * 10.0).round() / 10.0;
        e.total_utility_score = ((e.support_utility_score + e.parent_utility_score) * 10.0).round() / 10.0;

        let grp_key = format!("{}_LB{}", e.support_card_id, e.support_lb);
        let idx = entries.len();
        entries.push(e);
        by_support_group.entry(grp_key).or_default().push(idx);
    }

    let mut redundant_dup_ids = HashSet::new();
    for mut grp in by_support_group.into_values() {
        if grp.len() <= 2 {
            continue;
        }
        grp.sort_by(|&ia, &ib| {
            entries[ib]
                .parent_utility_score
                .total_cmp(&entries[ia].parent_utility_score)
                .then_with(|| entries[ia].days_since_login.cmp(&entries[ib].days_since_login))
        });
        for &idx in grp.iter().skip(2) {
            if entries[idx].parent_utility_score < 55.0 {
                redundant_dup_ids.insert(entries[idx].viewer_id);
            }
        }
    }

    for e in &mut entries {
        let used_in_plan = !e.used_in_slots.is_empty();
        let good_support = !e.user_owns_same_or_better
            && e.support_rarity == "SSR"
            && e.support_lb >= 4
            && e.support_utility_score >= 40.0;
        let good_parent = e.parent_utility_score >= 56.0;
        let is_dup = redundant_dup_ids.contains(&e.viewer_id);

        if used_in_plan {
            e.verdict = "keep_essential".to_string();
            e.verdict_label_ru = i18n::t("friend.verdict_essential");
            e.verdict_reason = i18n::t("friend.verdict_essential_reason");
            sum.keep_essential += 1;
        } else if is_dup && !good_parent {
            e.verdict = "duplicate".to_string();
            e.verdict_label_ru = i18n::t("friend.verdict_duplicate");
            e.verdict_reason = i18n::tf(
                "friend.verdict_duplicate_reason",
                &[&e.support_card_name, &e.support_lb.to_string()],
            );
            sum.duplicate_count += 1;
        } else if good_support || good_parent {
            e.verdict = "keep_useful".to_string();
            e.verdict_label_ru = i18n::t("friend.verdict_useful");
            e.verdict_reason = if good_support && good_parent {
                i18n::t("friend.verdict_useful_rare_both")
            } else if good_support {
                i18n::t("friend.verdict_useful_rare_sup")
            } else {
                i18n::t("friend.verdict_useful_sparks")
            };
            sum.keep_useful += 1;
        } else {
            e.verdict = "outdated".to_string();
            e.verdict_label_ru = i18n::t("friend.verdict_outdated");
            let mut reasons = Vec::new();
            if e.user_owns_same_or_better {
                reasons.push(i18n::t("friend.outdated_owned_sup"));
            } else if e.support_lb < 4 || e.support_rarity != "SSR" {
                reasons.push(i18n::t("friend.outdated_low_lb"));
            }
            if !good_parent {
                reasons.push(i18n::t("friend.outdated_weak_legacy"));
            }
            if e.days_since_login >= 60 {
                reasons.push(i18n::tf("friend.outdated_inactive", &[&e.days_since_login.to_string()]));
            }
            e.verdict_reason = format!("{}.", reasons.join("; "));
            sum.outdated_count += 1;
        }
    }

    entries.sort_by(|a, b| {
        verdict_order(&a.verdict)
            .cmp(&verdict_order(&b.verdict))
            .then_with(|| a.total_utility_score.total_cmp(&b.total_utility_score))
    });

    plan.friend_audit = entries;
    plan.friend_audit_summary = sum;
    compute_multi_slot_rentals(account, plan);
}

pub fn compute_multi_slot_rentals(account: &AccountData, plan: &mut TeamTrialsPlan) {
    struct Accum {
        account_id: String,
        trainer_name: String,
        is_following: bool,
        support_card_name: String,
        support_lb: i32,
        parent_name: String,
        parent_blue_tags: Vec<String>,
        parent_pink_tags: Vec<String>,
        covered_slots: Vec<String>,
        score: f64,
    }
    let mut map: HashMap<String, Accum> = HashMap::new();

    for cp in &plan.categories {
        for rp in &cp.runners {
            let slot_lbl = format!("{}: {}", cp.category_name_ru, rp.name);
            let mut slot_seen: HashSet<String> = HashSet::new();

            if let Some(bc) = &rp.deck.borrow_card {
                for ff in &account.following_friends {
                    if ff.support_card_id == bc.support_card_id && ff.support_limit_break >= 4 {
                        let aid = ff.viewer_id.to_string();
                        slot_seen.insert(aid.clone());
                        let ent = map.entry(aid.clone()).or_insert_with(|| Accum {
                            account_id: aid,
                            trainer_name: ff.name.clone(),
                            is_following: true,
                            support_card_name: bc.name.clone(),
                            support_lb: ff.support_limit_break,
                            parent_name: ff.parent_name.clone(),
                            parent_blue_tags: ff.parent_blue_tags.clone(),
                            parent_pink_tags: ff.parent_pink_tags.clone(),
                            covered_slots: Vec::new(),
                            score: 0.0,
                        });
                        if ent.support_card_name.is_empty() {
                            ent.support_card_name = bc.name.clone();
                            ent.support_lb = ff.support_limit_break;
                        }
                        if !ent.covered_slots.contains(&slot_lbl) {
                            ent.covered_slots.push(slot_lbl.clone());
                        }
                        ent.score += 120.0;
                    }
                }
            }

            for (rank, cand) in rp.parents.uma_moe_candidates.iter().take(5).enumerate() {
                if cand.account_id.is_empty() {
                    continue;
                }
                let ent = map.entry(cand.account_id.clone()).or_insert_with(|| Accum {
                    account_id: cand.account_id.clone(),
                    trainer_name: cand.trainer_name.clone(),
                    is_following: cand.is_following_friend,
                    support_card_name: String::new(),
                    support_lb: 0,
                    parent_name: cand.main_name.clone(),
                    parent_blue_tags: cand.blue_tags.clone(),
                    parent_pink_tags: cand.pink_tags.clone(),
                    covered_slots: Vec::new(),
                    score: 0.0,
                });
                if cand.is_following_friend {
                    ent.is_following = true;
                }
                if ent.parent_name.is_empty() && !cand.main_name.is_empty() {
                    ent.parent_name = cand.main_name.clone();
                }
                if ent.parent_blue_tags.is_empty() && !cand.blue_tags.is_empty() {
                    ent.parent_blue_tags = cand.blue_tags.clone();
                }
                if ent.parent_pink_tags.is_empty() && !cand.pink_tags.is_empty() {
                    ent.parent_pink_tags = cand.pink_tags.clone();
                }
                if !ent.covered_slots.contains(&slot_lbl) {
                    ent.covered_slots.push(slot_lbl.clone());
                }
                let weight = if slot_seen.contains(&cand.account_id) {
                    95.0
                } else {
                    100.0 - (rank as f64) * 10.0
                };
                ent.score += weight + (cand.combined_score * 0.15);
            }
        }
    }

    let mut list: Vec<MultiSlotRentalItem> = map
        .into_values()
        .filter(|a| a.covered_slots.len() >= 2)
        .map(|a| {
            let cnt = a.covered_slots.len();
            MultiSlotRentalItem {
                account_id: a.account_id,
                trainer_name: a.trainer_name,
                is_following: a.is_following,
                support_card_name: a.support_card_name,
                support_lb: a.support_lb,
                parent_name: a.parent_name,
                parent_blue_tags: a.parent_blue_tags,
                parent_pink_tags: a.parent_pink_tags,
                covered_slots: a.covered_slots,
                coverage_count: cnt,
                score: (a.score * 10.0).round() / 10.0,
            }
        })
        .collect();

    list.sort_by(|a, b| {
        b.coverage_count
            .cmp(&a.coverage_count)
            .then_with(|| b.is_following.cmp(&a.is_following))
            .then_with(|| b.score.total_cmp(&a.score))
    });
    list.truncate(12);
    plan.multi_slot_rentals = list;
}

fn verdict_order(v: &str) -> i32 {
    match v {
        "outdated" => 0,
        "duplicate" => 1,
        "keep_useful" => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_slot_rentals_finds_shared_trainers() {
        let mut acc = AccountData::default();
        acc.following_friends.push(FollowingFriend {
            viewer_id: 777001,
            name: "SharedHelper".into(),
            support_card_id: 30028,
            support_limit_break: 4,
            ..Default::default()
        });

        let mut plan = TeamTrialsPlan::default();
        let cand_shared = UmaMoeCandidate {
            account_id: "888002".into(),
            trainer_name: "MultiParent".into(),
            main_name: "El Condor Pasa".into(),
            combined_score: 220.0,
            ..Default::default()
        };
        let mut r1 = RunnerPlan {
            slot_key: "sprint_0".into(),
            name: "Curren Chan".into(),
            ..Default::default()
        };
        r1.deck.borrow_card = Some(DeckCardEntry { support_card_id: 30028, name: "Kitasan".into(), ..Default::default() });
        r1.parents.uma_moe_candidates.push(cand_shared.clone());

        let mut r2 = RunnerPlan {
            slot_key: "mile_0".into(),
            name: "Oguri Cap".into(),
            ..Default::default()
        };
        r2.deck.borrow_card = Some(DeckCardEntry { support_card_id: 30028, name: "Kitasan".into(), ..Default::default() });
        r2.parents.uma_moe_candidates.push(cand_shared);

        plan.categories.push(CategoryPlan {
            category_name_ru: "Sprint".into(),
            runners: vec![r1],
            ..Default::default()
        });
        plan.categories.push(CategoryPlan {
            category_name_ru: "Mile".into(),
            runners: vec![r2],
            ..Default::default()
        });

        compute_multi_slot_rentals(&acc, &mut plan);
        assert_eq!(plan.multi_slot_rentals.len(), 2);
        assert!(plan.multi_slot_rentals.iter().all(|m| m.coverage_count == 2));
    }
}
