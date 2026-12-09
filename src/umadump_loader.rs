use crate::master_db::compute_support_effects;
use crate::models::*;
use chrono::{DateTime, Local};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub fn val_i32(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0) as i32,
        Some(Value::String(s)) => s.trim().parse::<i32>().unwrap_or(0),
        _ => 0,
    }
}

pub fn val_i64(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

pub fn val_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

pub fn load_account(umadump_dir: &Path, master: &MasterData) -> AccountData {
    let mut acc = AccountData {
        umadump_dir: umadump_dir.to_string_lossy().into_owned(),
        ..Default::default()
    };
    if !umadump_dir.is_dir() {
        return acc;
    }

    let mut latest: Option<std::time::SystemTime> = None;
    let update_latest = |p: &Path, latest: &mut Option<std::time::SystemTime>| {
        if let Ok(m) = fs::metadata(p).and_then(|m| m.modified()) {
            if latest.map_or(true, |prev| m > prev) {
                *latest = Some(m);
            }
        }
    };

    let card_path = umadump_dir.join("card_data.json");
    if card_path.is_file() {
        update_latest(&card_path, &mut latest);
        if let Ok(txt) = fs::read_to_string(&card_path) {
            if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&txt) {
                for item in arr {
                    let Some(obj) = item.as_object() else { continue };
                    let card_id = val_i32(obj.get("card_id"));
                    let rarity = val_i32(obj.get("rarity"));
                    let talent_level = val_i32(obj.get("talent_level"));
                    let (mc, chara_id, name, chara_name) = if let Some(m) = master.cards.get(&card_id) {
                        (Some(m.clone()), m.chara_id, m.name.clone(), m.chara_name.clone())
                    } else {
                        let cid = if card_id > 100000 { card_id / 100 } else { card_id };
                        (None, cid, master.get_card_name(card_id), master.get_chara_name(cid))
                    };
                    let oc = OwnedCard {
                        card_id,
                        chara_id,
                        name,
                        chara_name,
                        rarity,
                        talent_level,
                        master: mc,
                    };
                    acc.owned_card_by_id.insert(oc.card_id, oc.clone());
                    acc.owned_cards.push(oc);
                }
            }
        }
    }

    let sup_path = umadump_dir.join("support_card_data.json");
    if sup_path.is_file() {
        update_latest(&sup_path, &mut latest);
        if let Ok(txt) = fs::read_to_string(&sup_path) {
            if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&txt) {
                for item in arr {
                    let Some(obj) = item.as_object() else { continue };
                    if acc.viewer_id == 0 {
                        acc.viewer_id = val_i64(obj.get("viewer_id"));
                    }
                    let support_card_id = val_i32(obj.get("support_card_id"));
                    let limit_break = val_i32(obj.get("limit_break_count"));
                    let exp = val_i32(obj.get("exp"));
                    let extra = obj.get("extra_data").and_then(|v| v.as_object());
                    let level = extra.map(|e| val_i32(e.get("level"))).unwrap_or(1);
                    let mut max_level = extra.map(|e| val_i32(e.get("max_level"))).unwrap_or(30);
                    let msc = if let Some(m) = master.support_cards.get(&support_card_id) {
                        if max_level <= 0 {
                            max_level = max_level_for_support(m.rarity, limit_break);
                        }
                        m.clone()
                    } else {
                        create_fallback_support(support_card_id)
                    };
                    let eval_lv = level.max(max_level);
                    let stats = compute_support_effects(&msc, eval_lv);
                    let general_score = compute_general_support_score(&msc, &stats, limit_break);
                    let osc = OwnedSupportCard {
                        support_card_id,
                        limit_break,
                        level,
                        max_level,
                        exp,
                        master: msc,
                        stats,
                        general_score,
                    };
                    acc.owned_support_by_id.insert(osc.support_card_id, osc.clone());
                    acc.owned_supports.push(osc);
                }
            }
        }
    }

    let tr_path = umadump_dir.join("trained_chara_data.json");
    if tr_path.is_file() {
        update_latest(&tr_path, &mut latest);
        if let Ok(txt) = fs::read_to_string(&tr_path) {
            if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&txt) {
                for item in arr {
                    let Some(obj) = item.as_object() else { continue };
                    if acc.viewer_id == 0 {
                        acc.viewer_id = val_i64(obj.get("viewer_id"));
                    }
                    acc.veterans.push(parse_trained_chara(obj, master));
                }
            }
        }
    }

    let fr_path = umadump_dir.join("friend_data.json");
    if fr_path.is_file() {
        update_latest(&fr_path, &mut latest);
        if let Ok(txt) = fs::read_to_string(&fr_path) {
            if let Ok(Value::Object(fr)) = serde_json::from_str::<Value>(&txt) {
                acc.friend_last_checked_time = val_str(fr.get("last_friend_checked_time"));
                let mut state_map: HashMap<i64, i32> = HashMap::new();
                if let Some(Value::Array(flist)) = fr.get("friend_list") {
                    for item in flist {
                        let Some(fd) = item.as_object() else { continue };
                        let fid = val_i64(fd.get("friend_viewer_id"));
                        let fstate = val_i32(fd.get("state"));
                        if fid > 0 && (fstate == 1 || fstate == 3) {
                            state_map.insert(fid, fstate);
                            if !acc.friend_viewer_ids.contains(&fid) {
                                acc.friend_viewer_ids.push(fid);
                            }
                        }
                    }
                }
                if let Some(Value::Array(summaries)) = fr.get("user_info_summary_list") {
                    for item in summaries {
                        let Some(ud) = item.as_object() else { continue };
                        let vid = val_i64(ud.get("viewer_id"));
                        let mut fstate = val_i32(ud.get("friend_state"));
                        if fstate != 1 && fstate != 3 {
                            if let Some(&mapped) = state_map.get(&vid) {
                                fstate = mapped;
                            } else {
                                continue;
                            }
                        }
                        let ff = parse_following_friend(ud, fstate, master);
                        if !acc.friend_viewer_ids.contains(&ff.viewer_id) {
                            acc.friend_viewer_ids.push(ff.viewer_id);
                        }
                        acc.friend_by_id.insert(ff.viewer_id, ff.clone());
                        acc.following_friends.push(ff);
                    }
                }
            }
        }
    }

    acc.last_dump_time = latest
        .map(|st| {
            let dt: DateTime<Local> = st.into();
            dt.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_else(|| "—".to_string());
    acc.is_loaded = !acc.owned_cards.is_empty() || !acc.owned_supports.is_empty() || !acc.veterans.is_empty();
    acc
}

fn parse_following_friend(ud: &serde_json::Map<String, Value>, fstate: i32, master: &MasterData) -> FollowingFriend {
    let mut ff = FollowingFriend {
        viewer_id: val_i64(ud.get("viewer_id")),
        name: val_str(ud.get("name")),
        friend_state: fstate,
        last_login_time: val_str(ud.get("last_login_time")),
        comment: val_str(ud.get("comment")),
        fan_count: val_i64(ud.get("fan")),
        ..Default::default()
    };
    if let Some(circle) = ud.get("circle_info").and_then(|v| v.as_object()) {
        ff.circle_name = val_str(circle.get("name"));
    }
    if let Some(usc) = ud.get("user_support_card").and_then(|v| v.as_object()) {
        ff.support_card_id = val_i32(usc.get("support_card_id"));
        ff.support_limit_break = val_i32(usc.get("limit_break_count"));
        ff.support_exp = val_i32(usc.get("exp"));
    }
    if ff.support_card_id <= 0 {
        ff.support_card_id = val_i32(ud.get("support_card_id"));
    }
    if ff.support_card_id > 0 {
        let msc = master
            .support_cards
            .get(&ff.support_card_id)
            .cloned()
            .unwrap_or_else(|| create_fallback_support(ff.support_card_id));
        ff.support_card_name = msc.full_name.clone();
        ff.support_type_name = msc.type_name().to_string();
        ff.support_rarity_label = rarity_label(msc.rarity).to_string();
        ff.support_level = max_level_for_support(msc.rarity, ff.support_limit_break);
        let stats = compute_support_effects(&msc, ff.support_level);
        ff.support_score = compute_general_support_score(&msc, &stats, ff.support_limit_break);
    }

    if let Some(utc) = ud.get("user_trained_chara").and_then(|v| v.as_object()) {
        ff.parent_card_id = val_i32(utc.get("card_id"));
        if let Some(pmc) = master.cards.get(&ff.parent_card_id) {
            ff.parent_chara_id = pmc.chara_id;
            ff.parent_name = pmc.name.clone();
        } else {
            ff.parent_chara_id = if ff.parent_card_id > 100000 {
                ff.parent_card_id / 100
            } else {
                ff.parent_card_id
            };
            ff.parent_name = master.get_card_name(ff.parent_card_id);
        }
        ff.parent_rank_score = val_i32(utc.get("rank_score"));
        ff.parent_rarity = val_i32(utc.get("rarity"));
        ff.parent_skill_count = val_i32(utc.get("skill_count"));

        if let Some(Value::Array(factors)) = utc.get("factor_info_array") {
            for item in factors {
                let Some(fd) = item.as_object() else { continue };
                let pf = resolve_factor(val_i32(fd.get("factor_id")), master);
                match pf.factor_type {
                    1 => {
                        ff.parent_blue_stars += pf.stars;
                        ff.parent_blue_tags.push(format!("{} {}★", pf.name, pf.stars));
                        *ff.parent_blue_map.entry(pf.name.clone()).or_insert(0) += pf.stars;
                    }
                    2 => {
                        ff.parent_pink_stars += pf.stars;
                        ff.parent_pink_tags.push(format!("{} {}★", pf.name, pf.stars));
                        *ff.parent_pink_map.entry(pf.name.clone()).or_insert(0) += pf.stars;
                    }
                    3 => {
                        ff.parent_green_tags.push(format!("{} {}★", pf.name, pf.stars));
                    }
                    _ => {
                        ff.parent_white_count += 1;
                        if ff.parent_white_tags.len() < 10 {
                            ff.parent_white_tags.push(format!("{} {}★", pf.name, pf.stars));
                        }
                    }
                }
                ff.parent_factors.push(pf);
            }
        }
    }
    ff
}

fn parse_trained_chara(d: &serde_json::Map<String, Value>, master: &MasterData) -> TrainedChara {
    let card_id = val_i32(d.get("card_id"));
    let (chara_id, name, chara_name) = if let Some(mc) = master.cards.get(&card_id) {
        (mc.chara_id, mc.name.clone(), mc.chara_name.clone())
    } else {
        let cid = if card_id > 100000 { card_id / 100 } else { card_id };
        (cid, master.get_card_name(card_id), master.get_chara_name(cid))
    };

    let mut tc = TrainedChara {
        trained_chara_id: val_i64(d.get("trained_chara_id")),
        card_id,
        chara_id,
        name,
        chara_name,
        speed: val_i32(d.get("speed")),
        stamina: val_i32(d.get("stamina")),
        power: val_i32(d.get("power")),
        guts: val_i32(d.get("guts")),
        wiz: val_i32(d.get("wiz")),
        rank_score: val_i32(d.get("rank_score")),
        rank: val_i32(d.get("rank")),
        rarity: val_i32(d.get("rarity")),
        talent_level: val_i32(d.get("talent_level")),
        scenario_id: val_i32(d.get("scenario_id")),
        running_style: val_i32(d.get("running_style")),
        fans: val_i32(d.get("fans")),
        wins: val_i32(d.get("wins")),
        create_time: val_str(d.get("create_time")),
        proper_turf: val_i32(d.get("proper_ground_turf")),
        proper_dirt: val_i32(d.get("proper_ground_dirt")),
        proper_short: val_i32(d.get("proper_distance_short")),
        proper_mile: val_i32(d.get("proper_distance_mile")),
        proper_medium: val_i32(d.get("proper_distance_middle")),
        proper_long: val_i32(d.get("proper_distance_long")),
        proper_front: val_i32(d.get("proper_running_style_nige")),
        proper_pace: val_i32(d.get("proper_running_style_senko")),
        proper_late: val_i32(d.get("proper_running_style_sashi")),
        proper_end: val_i32(d.get("proper_running_style_oikomi")),
        ..Default::default()
    };

    if let Some(Value::Array(skills)) = d.get("skill_array") {
        for item in skills {
            let Some(sd) = item.as_object() else { continue };
            let sk_id = val_i32(sd.get("skill_id"));
            if sk_id > 0 {
                tc.skill_ids.push(sk_id);
                let lv = val_i32(sd.get("level")).max(1);
                tc.skill_levels.insert(sk_id, lv);
            }
        }
    }

    if let Some(Value::Array(saddles)) = d.get("win_saddle_id_array") {
        for s in saddles {
            let id = val_i32(Some(s));
            if id > 0 {
                tc.win_saddles.push(id);
            }
        }
    }

    if let Some(Value::Array(factors)) = d.get("factor_info_array") {
        for item in factors {
            let Some(fd) = item.as_object() else { continue };
            let pf = resolve_factor(val_i32(fd.get("factor_id")), master);
            if pf.factor_type == 1 {
                tc.blue_stars_total += pf.stars;
                *tc.lineage_blue_stars.entry(pf.name.clone()).or_insert(0) += pf.stars;
            } else if pf.factor_type == 2 {
                tc.pink_stars_total += pf.stars;
                *tc.lineage_pink_stars.entry(pf.name.clone()).or_insert(0) += pf.stars;
            } else if pf.factor_type >= 4 {
                tc.white_stars_total += pf.stars;
            }
            tc.factors.push(pf);
        }
    }

    if let Some(Value::Array(suc)) = d.get("succession_chara_array") {
        for item in suc {
            let Some(scd) = item.as_object() else { continue };
            let pos = val_i32(scd.get("position_id"));
            if pos != 10 && pos != 20 {
                continue;
            }
            let gp_card_id = val_i32(scd.get("card_id"));
            let (gp_chara_id, gp_name) = if let Some(gmc) = master.cards.get(&gp_card_id) {
                (gmc.chara_id, gmc.name.clone())
            } else {
                let cid = if gp_card_id > 100000 { gp_card_id / 100 } else { gp_card_id };
                (cid, master.get_card_name(gp_card_id))
            };
            let mut gp = GrandparentInfo {
                position_id: pos,
                card_id: gp_card_id,
                chara_id: gp_chara_id,
                name: gp_name,
                rarity: val_i32(scd.get("rarity")),
                ..Default::default()
            };
            if let Some(Value::Array(gfac)) = scd.get("factor_info_array") {
                for gitem in gfac {
                    let Some(gfd) = gitem.as_object() else { continue };
                    let pf = resolve_factor(val_i32(gfd.get("factor_id")), master);
                    if pf.factor_type == 1 {
                        tc.blue_stars_total += pf.stars;
                        *tc.lineage_blue_stars.entry(pf.name.clone()).or_insert(0) += pf.stars;
                    } else if pf.factor_type == 2 {
                        tc.pink_stars_total += pf.stars;
                        *tc.lineage_pink_stars.entry(pf.name.clone()).or_insert(0) += pf.stars;
                    } else if pf.factor_type >= 4 {
                        tc.white_stars_total += pf.stars;
                    }
                    gp.factors.push(pf);
                }
            }
            if let Some(Value::Array(gsad)) = scd.get("win_saddle_id_array") {
                for s in gsad {
                    let id = val_i32(Some(s));
                    if id > 0 {
                        gp.win_saddles.push(id);
                    }
                }
            }
            tc.grandparents.push(gp);
        }
    }
    tc
}

fn create_fallback_support(sc_id: i32) -> MasterSupportCard {
    MasterSupportCard {
        support_card_id: sc_id,
        full_name: format!("Support #{}", sc_id),
        rarity: if sc_id >= 30000 { 3 } else if sc_id >= 20000 { 2 } else { 1 },
        support_card_type: 1,
        command_id: 101,
        ..Default::default()
    }
}

pub fn resolve_factor(factor_id: i32, master: &MasterData) -> ParsedFactor {
    let mut stars = factor_id % 100;
    if !(1..=3).contains(&stars) {
        stars = 1;
    }
    let group_id = factor_id / 100;
    if let Some(mf) = master.factors.get(&factor_id) {
        return ParsedFactor {
            factor_id,
            group_id,
            factor_type: mf.factor_type,
            stars: if mf.stars > 0 { mf.stars } else { stars },
            name: mf.name.clone(),
            color_group: mf.color_group().to_string(),
        };
    }

    if (100..600).contains(&factor_id) {
        let name = match group_id {
            1 => "Speed",
            2 => "Stamina",
            3 => "Power",
            4 => "Guts",
            _ => "Wit",
        };
        ParsedFactor {
            factor_id,
            group_id,
            factor_type: 1,
            stars,
            name: name.to_string(),
            color_group: "blue".to_string(),
        }
    } else if (1100..4000).contains(&factor_id) {
        let name = match group_id {
            11 => "Turf".to_string(),
            12 => "Dirt".to_string(),
            21 => "Front Runner".to_string(),
            22 => "Pace Chaser".to_string(),
            23 => "Late Surger".to_string(),
            24 => "End Closer".to_string(),
            31 => "Sprint".to_string(),
            32 => "Mile".to_string(),
            33 => "Medium".to_string(),
            34 => "Long".to_string(),
            _ => format!("Apt #{}", group_id),
        };
        ParsedFactor {
            factor_id,
            group_id,
            factor_type: 2,
            stars,
            name,
            color_group: "pink".to_string(),
        }
    } else if factor_id >= 10_000_000 {
        ParsedFactor {
            factor_id,
            group_id,
            factor_type: 3,
            stars,
            name: format!("Unique #{}", group_id),
            color_group: "green".to_string(),
        }
    } else {
        ParsedFactor {
            factor_id,
            group_id,
            factor_type: 4,
            stars,
            name: format!("Factor #{}", factor_id),
            color_group: "white".to_string(),
        }
    }
}

fn compute_general_support_score(msc: &MasterSupportCard, s: &ComputedSupportStats, lb: i32) -> f64 {
    let mut score = s.friendship_bonus * 0.65
        + s.training_eff * 1.4
        + s.mood_effect * 0.35
        + s.specialty_priority * 0.35
        + s.race_bonus * 0.8
        + s.initial_friendship * 0.3
        + (s.speed_bonus + s.stamina_bonus + s.power_bonus + s.guts_bonus + s.wit_bonus) * 9.0
        + s.skill_point_bonus * 14.0
        + s.hint_levels * 4.0
        + s.hint_freq * 0.15
        + (msc.rarity as f64) * 6.0
        + msc.curated_meta_bonus;
    if msc.support_card_type == 2 || msc.support_card_type == 3 {
        score += 18.0 + (lb as f64) * 4.0;
    }
    (score * 10.0).round() / 10.0
}
