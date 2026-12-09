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
                        .push(format!("{} (Перент #{})", slot_desc, rank));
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
            friend_state_label: if ff.friend_state == 3 { "Взаимный" } else { "Подписка" }.to_string(),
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
            e.support_note = "Карта не указана".to_string();
        } else if user_owns_same_or_better {
            e.support_note = format!("У вас уже есть (LB{}) — заимствовать не нужно", owned.unwrap().limit_break);
        } else if ff.support_rarity_label == "R"
            || (ff.support_rarity_label == "SR" && ff.support_limit_break < 4)
            || ff.support_limit_break < 3
        {
            sup_util = 8.0;
            e.support_note = format!("Низкий LB ({} LB{}) — слабо для заимствования", e.support_rarity, ff.support_limit_break);
        } else {
            sup_util = ff.support_score * 0.45;
            if ff.support_limit_break == 4 && ff.support_rarity_label == "SSR" {
                sup_util += 22.0;
            }
            if is_plan_borrow {
                let slots = used_borrow_slots.unwrap();
                sup_util += 65.0;
                e.support_note = format!("Нужна как Borrow в плане ({} слот.)", slots.len());
                for s in slots {
                    e.used_in_slots.push(format!("Дека: {}", s));
                }
            } else {
                e.support_note = format!(
                    "Нет у вас в таком LB (у вас {})",
                    owned.map(|o| format!("LB{}", o.limit_break)).unwrap_or_else(|| "нет".to_string())
                );
            }
        }
        e.support_utility_score = (sup_util * 10.0).round() / 10.0;

        e.is_enriched = ff.is_enriched_from_uma_moe;
        if ff.is_enriched_from_uma_moe {
            sum.enriched_count += 1;
        }
        e.parent_name = if ff.parent_name.is_empty() { "Нет данных".to_string() } else { ff.parent_name.clone() };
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
            e.parent_note = "Перент не выставлен".to_string();
            par_util = 0.0;
        } else if p_slots.is_some_and(|ps| !ps.is_empty()) {
            e.parent_note = format!("Подходит для {} слот. плана TT", p_slots.unwrap().len());
        } else if max_single_blue >= 3 && e.parent_white_count >= 4 {
            e.parent_note = format!("Хороший main 3★ синяя, {} бел.", e.parent_white_count);
        } else if blue_stars <= 1 && e.parent_white_count < 3 {
            e.parent_note = "Слабые искры (1★ синяя и мало белых)".to_string();
        } else {
            e.parent_note = format!("Синие {}★, розовые {}★, белые {}", blue_stars, main_pink, e.parent_white_count);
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
            e.verdict_label_ru = "Ключевой".to_string();
            e.verdict_reason = "Активно используется в вашем плане Team Trials.".to_string();
            sum.keep_essential += 1;
        } else if is_dup && !good_parent {
            e.verdict = "duplicate".to_string();
            e.verdict_label_ru = "Дубликат (можно отписаться)".to_string();
            e.verdict_reason = format!(
                "Эта карта ({} LB{}) уже есть у нескольких более сильных друзей, а перент не востребован.",
                e.support_card_name, e.support_lb
            );
            sum.duplicate_count += 1;
        } else if good_support || good_parent {
            e.verdict = "keep_useful".to_string();
            e.verdict_label_ru = "Полезный".to_string();
            e.verdict_reason = if good_support && good_parent {
                "Редкий MLB SSR (у вас нет) + хороший перент."
            } else if good_support {
                "Полезный MLB SSR, которого у вас нет в таком LB."
            } else {
                "Хорошие искры перента."
            }
            .to_string();
            sum.keep_useful += 1;
        } else {
            e.verdict = "outdated".to_string();
            e.verdict_label_ru = "Не актуален (можно удалить)".to_string();
            let mut reasons = Vec::new();
            if e.user_owns_same_or_better {
                reasons.push("карта поддержки уже есть у вас".to_string());
            } else if e.support_lb < 4 || e.support_rarity != "SSR" {
                reasons.push("карта не MLB SSR".to_string());
            }
            if !good_parent {
                reasons.push("перент слабее топ-кандидатов плана".to_string());
            }
            if e.days_since_login >= 60 {
                reasons.push(format!("не заходил {} дн.", e.days_since_login));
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
}

fn verdict_order(v: &str) -> i32 {
    match v {
        "outdated" => 0,
        "duplicate" => 1,
        "keep_useful" => 2,
        _ => 3,
    }
}
