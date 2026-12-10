use crate::http_native::{http_get_text, url_encode};
use crate::i18n;
use crate::models::*;
use crate::parent_opt::{
    count_stars_from_tags, get_pink_distance_factor_name, get_pink_distance_group_id, get_pink_surface_factor_name,
    get_pink_surface_group_id, required_stars_for_aptitude,
};
use crate::umadump_loader::{resolve_factor, val_i32, val_i64, val_str};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct UmaMoeSearchFilter {
    pub blue_group: i32,
    pub min_blue_stars: i32,
    pub white_keyword: String,
}

pub struct UmaMoeClient {
    cache_file: PathBuf,
    friend_cache_file: PathBuf,
    rate_lock: Mutex<Option<Instant>>,
}

impl UmaMoeClient {
    pub fn new(cache_dir: &Path) -> Self {
        let _ = fs::create_dir_all(cache_dir);
        Self {
            cache_file: cache_dir.join("umamoe_cache.json"),
            friend_cache_file: cache_dir.join("friends_umamoe_cache.json"),
            rate_lock: Mutex::new(None),
        }
    }

    pub fn load_slot_cache(&self) -> HashMap<String, Vec<UmaMoeCandidate>> {
        let Ok(txt) = fs::read_to_string(&self.cache_file) else {
            return HashMap::new();
        };
        serde_json::from_str(&txt).unwrap_or_default()
    }

    pub fn save_slot_cache(&self, cache: &HashMap<String, Vec<UmaMoeCandidate>>) {
        if let Ok(json) = serde_json::to_string(cache) {
            let _ = fs::write(&self.cache_file, json);
        }
    }

    pub fn load_friend_enrichment_cache(&self) -> HashMap<i64, UmaMoeCandidate> {
        let Ok(txt) = fs::read_to_string(&self.friend_cache_file) else {
            return HashMap::new();
        };
        let raw: HashMap<String, UmaMoeCandidate> = serde_json::from_str(&txt).unwrap_or_default();
        raw.into_iter()
            .filter_map(|(k, v)| k.parse::<i64>().ok().map(|id| (id, v)))
            .collect()
    }

    pub fn save_friend_enrichment_cache(&self, cache: &HashMap<i64, UmaMoeCandidate>) {
        let str_map: HashMap<String, &UmaMoeCandidate> = cache.iter().map(|(k, v)| (k.to_string(), v)).collect();
        if let Ok(json) = serde_json::to_string(&str_map) {
            let _ = fs::write(&self.friend_cache_file, json);
        }
    }

    pub fn test_api_key(&self, api_key: &str) -> (bool, String) {
        let key = api_key.trim();
        if key.is_empty() {
            return (false, i18n::t("umamoe.err_empty_key"));
        }
        match self.api_get("https://uma.moe/api/v3/search?search_type=inheritance&limit=1&max_follower_num=999", key) {
            Ok(resp) => {
                if let Ok(Value::Object(d)) = serde_json::from_str::<Value>(&resp) {
                    if d.contains_key("items") {
                        let tot = d.get("total").map(|v| v.to_string()).unwrap_or_else(|| "?".to_string());
                        return (true, i18n::tf("umamoe.test_ok", &[&tot]));
                    }
                }
                (false, i18n::t("umamoe.test_unexpected"))
            }
            Err(e) => (false, e),
        }
    }

    pub fn lookup_trainer_inheritance(&self, master: &MasterData, viewer_id: i64, api_key: &str) -> Option<UmaMoeCandidate> {
        let key = api_key.trim();
        if viewer_id <= 0 || key.is_empty() {
            return None;
        }
        let url = format!("https://uma.moe/api/v3/search?trainer_id={}&limit=3", viewer_id);
        let json = self.api_get(&url, key).ok()?;
        let (parsed, _) = parse_search_response(master, &json);
        let mut c = parsed.into_iter().next()?;
        c.is_following_friend = true;
        c.source_label = i18n::t("parent.src_friend_full");
        Some(c)
    }

    pub fn search_rental_parents_for_runner(
        &self,
        master: &MasterData,
        runner: &RunnerPlan,
        api_key: &str,
        following_ids: &HashSet<i64>,
    ) -> (Vec<UmaMoeCandidate>, String) {
        self.search_rental_parents_with_filter(master, runner, api_key, following_ids, None)
    }

    pub fn search_rental_parents_with_filter(
        &self,
        master: &MasterData,
        runner: &RunnerPlan,
        api_key: &str,
        following_ids: &HashSet<i64>,
        filter: Option<&UmaMoeSearchFilter>,
    ) -> (Vec<UmaMoeCandidate>, String) {
        let key = api_key.trim();
        if key.is_empty() {
            return (Vec::new(), i18n::t("umamoe.err_no_key_settings"));
        }

        let cat = runner.category_index;
        let surf_name = get_pink_surface_factor_name(cat);
        let dist_name = get_pink_distance_factor_name(cat);
        let surf_group = get_pink_surface_group_id(cat);
        let dist_group = get_pink_distance_group_id(cat);

        let (trainee_surf, trainee_dist) = master
            .cards
            .get(&runner.card_id)
            .map(|mc| (mc.get_surface_aptitude(cat), mc.get_distance_aptitude(cat)))
            .unwrap_or((7, 7));

        let (p1_surf, p1_dist) = runner
            .parents
            .parent_1
            .as_ref()
            .map(|p1| (extract_stars(&p1.pink_tags, surf_name), extract_stars(&p1.pink_tags, dist_name)))
            .unwrap_or((0, 0));

        let need_surf = (required_stars_for_aptitude(trainee_surf, 7) - p1_surf).max(0);
        let need_dist = (required_stars_for_aptitude(trainee_dist, 7) - p1_dist).max(0);

        let (target_pink_label, target_pink_group, min_pink_stars) = if need_surf > 0 {
            (surf_name, surf_group, need_surf.clamp(3, 9))
        } else if need_dist > 0 {
            (dist_name, dist_group, need_dist.clamp(3, 9))
        } else {
            (dist_name, dist_group, 4)
        };

        let pink_strict = make_spark_range(target_pink_group, min_pink_stars, 9);
        let pink_any = make_spark_range(target_pink_group, 1, 9);

        let custom_blue = filter.map(|f| f.blue_group).unwrap_or(0);
        let blue_group = if (1..=5).contains(&custom_blue) {
            custom_blue
        } else if cat == 3 || cat == 2 {
            2
        } else {
            3
        };
        let min_blue = filter
            .map(|f| f.min_blue_stars)
            .filter(|&v| v > 0)
            .unwrap_or(6)
            .clamp(3, 9);
        let blue_label = match blue_group {
            1 => "Speed",
            2 => "Stamina",
            3 => "Power",
            4 => "Guts",
            5 => "Wit",
            _ => "Power",
        };
        let blue_strict = make_spark_range(blue_group, min_blue, 9);

        let mut white_groups: Vec<i32> = Vec::new();
        if let Some(kw) = filter.map(|f| f.white_keyword.trim()).filter(|s| !s.is_empty()) {
            let kw_low = kw.to_lowercase();
            for mf in master.factors.values() {
                if mf.factor_type >= 4 && mf.name.to_lowercase().contains(&kw_low) {
                    if !white_groups.contains(&mf.factor_group_id) {
                        white_groups.push(mf.factor_group_id);
                        if white_groups.len() >= 3 {
                            break;
                        }
                    }
                }
            }
        }
        let white_sparks_param = if !white_groups.is_empty() {
            white_groups
                .iter()
                .map(|&g| make_spark_range(g, 1, 3))
                .collect::<Vec<_>>()
                .join(",")
        } else {
            String::new()
        };

        let mut excl = vec![runner.card_id.to_string()];
        if let Some(p1) = &runner.parents.parent_1 {
            if p1.card_id > 0 {
                excl.push(p1.card_id.to_string());
            }
        }

        let mut q1 = base_query(runner.card_id, &excl);
        q1.push(("pink_sparks".into(), pink_strict.clone()));
        q1.push(("blue_sparks".into(), blue_strict));
        if !white_sparks_param.is_empty() {
            q1.push(("white_sparks".into(), white_sparks_param));
        }

        let mut q2 = base_query(runner.card_id, &excl);
        q2.push(("pink_sparks".into(), pink_strict));

        let mut q3 = base_query(runner.card_id, &excl);
        q3.push(("pink_sparks".into(), pink_any));
        q3.push(("min_white_count".into(), "4".into()));

        let mut q4 = base_query(runner.card_id, &excl);
        q4.push(("min_win_count".into(), "6".into()));

        let tiers = [
            (format!("{} ≥ {}★ + {} ≥ {}★", target_pink_label, min_pink_stars, blue_label, min_blue), q1),
            (i18n::tf("umamoe.tier2_label", &[target_pink_label, &min_pink_stars.to_string()]), q2),
            (format!("{} ≥ 1★ + White ≥ 4", target_pink_label), q3),
            (i18n::t("umamoe.tier4_label"), q4),
        ];

        let mut candidates = Vec::new();
        let mut seen_keys = HashSet::new();
        let mut last_err = String::new();
        let mut matched_tier = String::new();
        let mut matched_total = String::new();

        for (label, params) in &tiers {
            let url = build_url("https://uma.moe/api/v3/search", params);
            match self.api_get(&url, key) {
                Ok(json) => {
                    let (parsed, total_str) = parse_search_response(master, &json);
                    let mut added = 0;
                    for mut c in parsed {
                        if c.main_chara_id == runner.chara_id {
                            continue;
                        }
                        if runner.parents.parent_1.as_ref().is_some_and(|p1| c.main_chara_id == p1.chara_id) {
                            continue;
                        }
                        if !seen_keys.insert(c.candidate_key.clone()) {
                            continue;
                        }
                        if let Ok(acc_id) = c.account_id.parse::<i64>() {
                            if following_ids.contains(&acc_id) {
                                c.is_following_friend = true;
                                c.source_label = i18n::t("parent.src_friend_umamoe");
                            } else {
                                c.source_label = i18n::t("parent.src_umamoe");
                            }
                        } else {
                            c.source_label = i18n::t("parent.src_umamoe");
                        }
                        candidates.push(c);
                        added += 1;
                    }
                    if added > 0 && matched_tier.is_empty() {
                        matched_tier = label.clone();
                        matched_total = total_str;
                    }
                    if candidates.len() >= 12 {
                        break;
                    }
                }
                Err(e) => {
                    last_err = e;
                    if last_err.contains("401") || last_err.contains("403") {
                        break;
                    }
                }
            }
        }

        let msg = if !candidates.is_empty() {
            i18n::tf(
                "umamoe.search_ok",
                &[
                    &candidates.len().to_string(),
                    if matched_total.is_empty() { "?" } else { &matched_total },
                    &matched_tier,
                ],
            )
        } else if !last_err.is_empty() {
            i18n::tf("umamoe.search_err", &[&last_err])
        } else {
            i18n::t("umamoe.search_empty")
        };
        (candidates, msg)
    }

    pub fn search_support_borrow_holders(
        &self,
        support_card_id: i32,
        api_key: &str,
        account: &AccountData,
    ) -> (Vec<SupportHolderRow>, String) {
        let mut list = Vec::new();
        let mut seen_ids = HashSet::new();

        let mut matched_friends: Vec<&FollowingFriend> = account
            .following_friends
            .iter()
            .filter(|ff| ff.support_card_id == support_card_id && ff.support_limit_break >= 3)
            .collect();
        matched_friends.sort_by(|a, b| {
            b.support_limit_break
                .cmp(&a.support_limit_break)
                .then_with(|| b.last_login_time.cmp(&a.last_login_time))
        });

        let mut friend_matches = 0;
        for ff in matched_friends {
            let aid = ff.viewer_id.to_string();
            seen_ids.insert(aid.clone());
            list.push(SupportHolderRow {
                account_id: aid,
                trainer_name: ff.name.clone(),
                follower_num: -1,
                limit_break: ff.support_limit_break,
                last_updated: ff.last_login_time.clone(),
                is_friend: true,
            });
            friend_matches += 1;
        }

        let key = api_key.trim();
        if key.is_empty() {
            let msg = if friend_matches > 0 {
                i18n::tf("umamoe.borrow_friends_no_key", &[&friend_matches.to_string()])
            } else {
                i18n::t("umamoe.borrow_no_key")
            };
            return (list, msg);
        }

        let (mut uma_rows, total_found, mut err) = self.query_support_holders(support_card_id, 4, true, key);
        let note = if !uma_rows.is_empty() {
            i18n::tf("umamoe.borrow_mlb", &[&uma_rows.len().to_string(), &total_found])
        } else if err.is_empty() {
            let (r2, t2, e2) = self.query_support_holders(support_card_id, 3, true, key);
            err = e2;
            if !r2.is_empty() {
                uma_rows = r2;
                i18n::tf("umamoe.borrow_lb3", &[&uma_rows.len().to_string(), &t2])
            } else if err.is_empty() {
                let (r3, t3, e3) = self.query_support_holders(support_card_id, 4, false, key);
                err = e3;
                if !r3.is_empty() {
                    uma_rows = r3;
                    i18n::tf("umamoe.borrow_mlb_full", &[&t3])
                } else {
                    i18n::t("umamoe.borrow_absent")
                }
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        for row in uma_rows {
            if seen_ids.insert(row.account_id.clone()) {
                list.push(row);
            }
        }

        let status = if !err.is_empty() {
            i18n::tf("umamoe.borrow_friends_err", &[&friend_matches.to_string(), &err])
        } else {
            i18n::tf("umamoe.borrow_friends_ok", &[&friend_matches.to_string(), &note])
        };
        (list, status)
    }

    fn query_support_holders(
        &self,
        support_card_id: i32,
        min_lb: i32,
        only_open: bool,
        api_key: &str,
    ) -> (Vec<SupportHolderRow>, String, String) {
        let mut q = vec![
            ("search_type".into(), "support_cards".into()),
            ("support_card_id".into(), support_card_id.to_string()),
            ("min_limit_break".into(), min_lb.to_string()),
            ("limit".into(), "25".into()),
            ("page".into(), "0".into()),
        ];
        if only_open {
            q.push(("max_follower_num".into(), "999".into()));
        }
        let url = build_url("https://uma.moe/api/v3/search", &q);
        let json = match self.api_get(&url, api_key) {
            Ok(j) => j,
            Err(e) => return (Vec::new(), "0".to_string(), e),
        };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&json) else {
            return (Vec::new(), "0".to_string(), i18n::t("umamoe.bad_json"));
        };
        let total_str = root.get("total").map(|v| v.to_string()).unwrap_or_else(|| "0".to_string());
        let mut list = Vec::new();
        if let Some(Value::Array(items)) = root.get("items") {
            for rec_v in items {
                let Some(rec) = rec_v.as_object() else { continue };
                let sc = rec.get("support_card").and_then(|v| v.as_object());
                list.push(SupportHolderRow {
                    account_id: val_str(rec.get("account_id")),
                    trainer_name: val_str(rec.get("trainer_name")),
                    follower_num: rec.get("follower_num").map(|v| val_i32(Some(v))).unwrap_or(0),
                    limit_break: sc.map(|s| val_i32(s.get("limit_break_count"))).unwrap_or(min_lb),
                    last_updated: val_str(rec.get("last_updated")),
                    is_friend: false,
                });
            }
        }
        list.sort_by(|a, b| b.limit_break.cmp(&a.limit_break).then_with(|| a.follower_num.cmp(&b.follower_num)));
        (list, total_str, String::new())
    }

    fn api_get(&self, url: &str, api_key: &str) -> Result<String, String> {
        {
            let mut last = self.rate_lock.lock().unwrap();
            if let Some(prev) = *last {
                let elapsed = prev.elapsed();
                if elapsed < Duration::from_millis(420) {
                    thread::sleep(Duration::from_millis(420) - elapsed);
                }
            }
            *last = Some(Instant::now());
        }

        let hdrs = [
            ("Accept", "application/json"),
            ("X-API-Key", api_key),
        ];

        for attempt in 0..3 {
            match http_get_text(url, &hdrs, 15000) {
                Ok((status, body)) => {
                    if (200..300).contains(&status) {
                        return Ok(body);
                    }
                    if status == 401 || status == 403 {
                        return Err(i18n::tf("umamoe.http_auth", &[&status.to_string()]));
                    }
                    if (status == 429 || status >= 500) && attempt < 2 {
                        thread::sleep(Duration::from_millis(1200 * (attempt + 1) as u64));
                        continue;
                    }
                    return Err(i18n::tf("umamoe.http_err", &[&status.to_string()]));
                }
                Err(e) => {
                    if attempt < 2 {
                        thread::sleep(Duration::from_millis(1000));
                        continue;
                    }
                    return Err(e);
                }
            }
        }
        Err(i18n::t("umamoe.retry_exceeded"))
    }
}

fn make_spark_range(group_prefix: i32, min_stars: i32, max_stars: i32) -> String {
    (min_stars..=max_stars)
        .map(|st| (group_prefix * 100 + st).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn base_query(trainee_card_id: i32, excl: &[String]) -> Vec<(String, String)> {
    let mut q = vec![
        ("search_type".into(), "inheritance".into()),
        ("max_follower_num".into(), "999".into()),
        ("player_chara_id".into(), trainee_card_id.to_string()),
        ("sort_by".into(), "white_count".into()),
        ("sort_order".into(), "desc".into()),
        ("limit".into(), "30".into()),
        ("page".into(), "0".into()),
    ];
    if !excl.is_empty() {
        q.push(("exclude_main_parent_id".into(), excl.join(",")));
    }
    q
}

fn build_url(base: &str, params: &[(String, String)]) -> String {
    let mut out = String::from(base);
    let mut first = true;
    for (k, v) in params {
        if v.is_empty() {
            continue;
        }
        out.push(if first { '?' } else { '&' });
        first = false;
        out.push_str(&url_encode(k));
        out.push('=');
        out.push_str(&url_encode(v).replace("%2C", ","));
    }
    out
}

fn parse_search_response(master: &MasterData, json: &str) -> (Vec<UmaMoeCandidate>, String) {
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(json) else {
        return (Vec::new(), "0".to_string());
    };
    let total_str = root.get("total").map(|v| v.to_string()).unwrap_or_else(|| "0".to_string());
    let mut list = Vec::new();
    let Some(Value::Array(items)) = root.get("items") else {
        return (list, total_str);
    };

    for rec_v in items {
        let Some(rec) = rec_v.as_object() else { continue };
        let Some(inh) = rec.get("inheritance").and_then(|v| v.as_object()) else { continue };

        let main_card_id = val_i32(inh.get("main_parent_id"));
        let left_card_id = val_i32(inh.get("parent_left_id"));
        let right_card_id = val_i32(inh.get("parent_right_id"));
        let inh_id = val_i32(inh.get("inheritance_id"));
        let account_id = val_str(rec.get("account_id"));

        let mut c = UmaMoeCandidate {
            candidate_key: format!("{}:{}:{}", account_id, inh_id, main_card_id),
            account_id,
            trainer_name: val_str(rec.get("trainer_name")),
            follower_num: rec.get("follower_num").map(|v| val_i32(Some(v))).unwrap_or(-1),
            borrow_copy_count: val_i64(rec.get("borrow_copy_count")),
            last_updated: val_str(rec.get("last_updated")),
            main_card_id,
            main_chara_id: resolve_chara_id(master, main_card_id),
            main_name: master.get_card_name(main_card_id),
            left_card_id,
            left_chara_id: resolve_chara_id(master, left_card_id),
            left_name: if left_card_id > 0 { master.get_card_name(left_card_id) } else { String::new() },
            right_card_id,
            right_chara_id: resolve_chara_id(master, right_card_id),
            right_name: if right_card_id > 0 { master.get_card_name(right_card_id) } else { String::new() },
            parent_rank: val_i32(inh.get("parent_rank")),
            win_count: val_i32(inh.get("win_count")),
            white_count: val_i32(inh.get("white_count")),
            api_affinity_score: val_i32(inh.get("affinity_score")),
            ..Default::default()
        };

        parse_aggregate_sparks(master, inh.get("blue_sparks"), 1, &mut c.blue_spark_ids, &mut c.blue_tags);
        parse_aggregate_sparks(master, inh.get("pink_sparks"), 2, &mut c.pink_spark_ids, &mut c.pink_tags);

        let main_green = val_i32(inh.get("main_green_factors"));
        if main_green > 0 {
            let gf = resolve_factor(main_green, master);
            c.green_tags.push(format!("{} {}★", gf.name, gf.stars));
        }

        if let Some(Value::Array(whites)) = inh.get("main_white_factors") {
            for w in whites.iter().take(10) {
                let fid = val_i32(Some(w));
                if fid > 0 {
                    let wf = resolve_factor(fid, master);
                    c.white_tags.push(format!("{} {}★", wf.name, wf.stars));
                }
            }
        }

        parse_int_list(inh.get("main_win_saddles"), &mut c.main_win_saddles);
        parse_int_list(inh.get("left_win_saddles"), &mut c.left_win_saddles);
        parse_int_list(inh.get("right_win_saddles"), &mut c.right_win_saddles);

        list.push(c);
    }
    (list, total_str)
}

fn parse_int_list(val: Option<&Value>, dest: &mut Vec<i32>) {
    if let Some(Value::Array(arr)) = val {
        for v in arr {
            let n = val_i32(Some(v));
            if n > 0 {
                dest.push(n);
            }
        }
    }
}

fn parse_aggregate_sparks(master: &MasterData, val: Option<&Value>, factor_type: i32, ids_out: &mut Vec<i32>, tags_out: &mut Vec<String>) {
    let Some(Value::Array(arr)) = val else { return };
    for v in arr {
        let agg_id = val_i32(Some(v));
        if agg_id <= 0 {
            continue;
        }
        ids_out.push(agg_id);
        let prefix = agg_id / 100;
        let stars = (agg_id % 100).max(1);
        let name = if let Some(mf) = master.factors.get(&(prefix * 100 + 1)) {
            if !mf.name.is_empty() {
                mf.name.clone()
            } else {
                resolve_factor(prefix * 100 + 1, master).name
            }
        } else {
            let _ = factor_type;
            resolve_factor(prefix * 100 + 1, master).name
        };
        tags_out.push(format!("{} {}★", name, stars));
    }
}

fn resolve_chara_id(master: &MasterData, card_id: i32) -> i32 {
    if let Some(mc) = master.cards.get(&card_id) {
        return mc.chara_id;
    }
    if card_id > 100000 { card_id / 100 } else { card_id }
}

fn extract_stars(tags: &[String], factor_name: &str) -> i32 {
    let low_pref = format!("{} ", factor_name.to_lowercase());
    for t in tags {
        if t.to_lowercase().starts_with(&low_pref) {
            return count_stars_from_tags(std::slice::from_ref(t));
        }
    }
    0
}
