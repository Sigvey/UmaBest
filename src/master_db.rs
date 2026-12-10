use crate::i18n;
use crate::models::*;
use crate::skill_eval::parse_skill_compat;
use crate::sqlite_native::{prepare_safe_copy, SqliteApi};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

const MILESTONE_LEVELS: [i32; 11] = [1, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50];
const EMBEDDED_EVENT_SKILLS_JSON: &str = include_str!("../assets/support_event_skills.json");

pub fn select_newest_existing_file(candidates: Vec<PathBuf>) -> Option<PathBuf> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut best: Option<(std::time::SystemTime, u64, PathBuf)> = None;
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let key = fs::canonicalize(&path)
            .unwrap_or_else(|_| path.clone())
            .to_string_lossy()
            .to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        let len = meta.len();
        let is_better = match &best {
            None => true,
            Some((b_time, b_len, _)) => mtime > *b_time || (mtime == *b_time && len > *b_len),
        };
        if is_better {
            best = Some((mtime, len, path));
        }
    }
    best.map(|(_, _, p)| p)
}

pub fn find_master_db_path(configured_path: &str, app_dir: &Path) -> Option<PathBuf> {
    if !configured_path.trim().is_empty() {
        let cfg = PathBuf::from(configured_path.trim());
        if cfg.is_file() {
            return Some(cfg);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    candidates.push(app_dir.join("master.mdb"));

    if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") {
        if let Ok(steam_path_str) = hkcu.get_value::<String, _>("SteamPath") {
            let steam_path = PathBuf::from(steam_path_str.replace('/', "\\"));
            candidates.push(
                steam_path
                    .join("steamapps")
                    .join("common")
                    .join("UmamusumePrettyDerby")
                    .join("UmamusumePrettyDerby_Data")
                    .join("Persistent")
                    .join("master")
                    .join("master.mdb"),
            );
            let vdf = steam_path.join("steamapps").join("libraryfolders.vdf");
            if let Ok(txt) = fs::read_to_string(&vdf) {
                for line in txt.lines() {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                        let rest = rest.trim();
                        if let Some(inner) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                            let lib = PathBuf::from(inner.replace("\\\\", "\\"));
                            candidates.push(
                                lib.join("steamapps")
                                    .join("common")
                                    .join("UmamusumePrettyDerby")
                                    .join("UmamusumePrettyDerby_Data")
                                    .join("Persistent")
                                    .join("master")
                                    .join("master.mdb"),
                            );
                        }
                    }
                }
            }
        }
    }

    candidates.push(PathBuf::from(
        r"C:\Program Files (x86)\Steam\steamapps\common\UmamusumePrettyDerby\UmamusumePrettyDerby_Data\Persistent\master\master.mdb",
    ));
    if let Ok(user_prof) = std::env::var("USERPROFILE") {
        let up = PathBuf::from(user_prof);
        candidates.push(up.join(r"AppData\LocalLow\Cygames\UmamusumePrettyDerby\master\master.mdb"));
        candidates.push(up.join(r"AppData\LocalLow\Cygames\umamusume\master\master.mdb"));
    }

    select_newest_existing_file(candidates)
}

pub fn load_master_db(configured_path: &str, app_dir: &Path) -> MasterData {
    let mut data = MasterData {
        latest_scenario_id: 5,
        ..Default::default()
    };

    let resolved = find_master_db_path(configured_path, app_dir);
    let Some(resolved_path) = resolved else {
        data.is_loaded = false;
        data.load_message = i18n::t("master.err_not_found");
        seed_fallback_scenarios(&mut data);
        seed_curated_fallbacks(&mut data);
        return data;
    };

    data.master_path = resolved_path.to_string_lossy().into_owned();

    let cached_copy = match prepare_safe_copy(&resolved_path) {
        Ok(p) => p,
        Err(e) => {
            data.is_loaded = false;
            data.load_message = i18n::tf("master.err_access", &[&e]);
            seed_fallback_scenarios(&mut data);
            seed_curated_fallbacks(&mut data);
            return data;
        }
    };

    let api = match SqliteApi::load() {
        Ok(a) => a,
        Err(e) => {
            data.is_loaded = false;
            data.load_message = e;
            seed_fallback_scenarios(&mut data);
            seed_curated_fallbacks(&mut data);
            return data;
        }
    };

    let db = match api.open_readonly(&cached_copy) {
        Ok(h) => h,
        Err(e) => {
            data.is_loaded = false;
            data.load_message = i18n::tf("master.err_open", &[&e]);
            seed_fallback_scenarios(&mut data);
            seed_curated_fallbacks(&mut data);
            return data;
        }
    };

    let mut card_full_names: HashMap<i32, String> = HashMap::new();
    let mut card_titles: HashMap<i32, String> = HashMap::new();
    let mut support_full_names: HashMap<i32, String> = HashMap::new();
    let mut support_titles: HashMap<i32, String> = HashMap::new();
    let mut support_chara_names: HashMap<i32, String> = HashMap::new();
    let mut support_unique_texts: HashMap<i32, String> = HashMap::new();
    let mut skill_names: HashMap<i32, String> = HashMap::new();
    let mut skill_descs: HashMap<i32, String> = HashMap::new();
    let mut factor_names: HashMap<i32, String> = HashMap::new();
    let mut scenario_names: HashMap<i32, String> = HashMap::new();

    api.query(
        db,
        "SELECT category, \"index\", text FROM text_data WHERE category IN (4,5,6,32,47,48,75,76,77,119,147,151,155)",
        |sq, stmt| {
            let cat = sq.col_int(stmt, 0);
            let idx = sq.col_int(stmt, 1);
            let txt = sq.read_utf8(stmt, 2);
            match cat {
                4 => { card_full_names.insert(idx, txt); }
                5 => { card_titles.insert(idx, txt); }
                6 => { data.chara_names.insert(idx, txt); }
                32 => { data.race_names.insert(idx, txt); }
                47 => { skill_names.insert(idx, txt); }
                48 => { skill_descs.insert(idx, txt); }
                75 => { support_full_names.insert(idx, txt); }
                76 => { support_titles.insert(idx, txt); }
                77 => { support_chara_names.insert(idx, txt); }
                119 => { scenario_names.insert(idx, txt); }
                147 => { factor_names.insert(idx, txt); }
                151 => { data.effect_names.insert(idx, txt); }
                155 => { support_unique_texts.insert(idx, txt); }
                _ => {}
            }
        },
    );

    api.query(
        db,
        "SELECT id, rarity, group_id, group_rate, grade_value, skill_category, precondition_1, condition_1, condition_2, icon_id, \
         float_ability_time_1, ability_type_1_1, float_ability_value_1_1, target_type_1_1, \
         ability_type_1_2, float_ability_value_1_2, target_type_1_2, \
         ability_type_1_3, float_ability_value_1_3, target_type_1_3, \
         float_ability_time_2, ability_type_2_1, float_ability_value_2_1, target_type_2_1 \
         FROM skill_data",
        |sq, stmt| {
            let skill_id = sq.col_int(stmt, 0);
            let mut s = MasterSkill {
                skill_id,
                rarity: sq.col_int(stmt, 1),
                group_id: sq.col_int(stmt, 2),
                group_rate: sq.col_int(stmt, 3),
                grade_value: sq.col_int(stmt, 4),
                skill_category: sq.col_int(stmt, 5),
                precondition_1: sq.read_utf8(stmt, 6),
                condition_1: sq.read_utf8(stmt, 7),
                condition_2: sq.read_utf8(stmt, 8),
                icon_id: sq.col_int(stmt, 9),
                float_ability_time_1: sq.col_int(stmt, 10),
                ability_type_1_1: sq.col_int(stmt, 11),
                float_ability_value_1_1: sq.col_int(stmt, 12),
                target_type_1_1: sq.col_int(stmt, 13),
                ability_type_1_2: sq.col_int(stmt, 14),
                float_ability_value_1_2: sq.col_int(stmt, 15),
                target_type_1_2: sq.col_int(stmt, 16),
                ability_type_1_3: sq.col_int(stmt, 17),
                float_ability_value_1_3: sq.col_int(stmt, 18),
                target_type_1_3: sq.col_int(stmt, 19),
                float_ability_time_2: sq.col_int(stmt, 20),
                ability_type_2_1: sq.col_int(stmt, 21),
                float_ability_value_2_1: sq.col_int(stmt, 22),
                target_type_2_1: sq.col_int(stmt, 23),
                name: skill_names.get(&skill_id).cloned().unwrap_or_else(|| format!("Skill #{}", skill_id)),
                description: skill_descs.get(&skill_id).cloned().unwrap_or_default(),
                ..Default::default()
            };
            parse_skill_compat(&mut s);
            data.skills.insert(s.skill_id, s);
        },
    );

    api.query(
        db,
        "SELECT id, need_skill_point FROM single_mode_skill_need_point",
        |sq, stmt| {
            let sid = sq.col_int(stmt, 0);
            let pts = sq.col_int(stmt, 1);
            if let Some(sk) = data.skills.get_mut(&sid) {
                sk.base_sp_cost = pts;
            }
        },
    );

    let mut skill_set_first: HashMap<i32, i32> = HashMap::new();
    api.query(db, "SELECT id, skill_id1 FROM skill_set", |sq, stmt| {
        skill_set_first.insert(sq.col_int(stmt, 0), sq.col_int(stmt, 1));
    });

    let mut avail_map: HashMap<i32, Vec<MasterAwakeningSkill>> = HashMap::new();
    api.query(
        db,
        "SELECT available_skill_set_id, skill_id, need_rank FROM available_skill_set",
        |sq, stmt| {
            let set_id = sq.col_int(stmt, 0);
            avail_map.entry(set_id).or_default().push(MasterAwakeningSkill {
                skill_id: sq.col_int(stmt, 1),
                need_rank: sq.col_int(stmt, 2),
            });
        },
    );

    api.query(
        db,
        "SELECT id, chara_id, default_rarity, available_skill_set_id, talent_speed, talent_stamina, talent_pow, talent_guts, talent_wiz, running_style FROM card_data",
        |sq, stmt| {
            let card_id = sq.col_int(stmt, 0);
            let chara_id = sq.col_int(stmt, 1);
            let default_rarity = sq.col_int(stmt, 2);
            let avail_id = sq.col_int(stmt, 3);
            let chara_name = data.get_chara_name(chara_id);
            let name = card_full_names.get(&card_id).cloned().unwrap_or_else(|| chara_name.clone());
            let card_title = card_titles.get(&card_id).cloned().unwrap_or_default();
            let aw_list = avail_map.get(&avail_id).cloned().unwrap_or_default();
            let c = MasterCard {
                card_id,
                chara_id,
                name,
                card_title,
                chara_name,
                default_rarity,
                talent_speed: sq.col_int(stmt, 4),
                talent_stamina: sq.col_int(stmt, 5),
                talent_pow: sq.col_int(stmt, 6),
                talent_guts: sq.col_int(stmt, 7),
                talent_wiz: sq.col_int(stmt, 8),
                default_running_style: sq.col_int(stmt, 9),
                awakening_skills: aw_list,
                ..Default::default()
            };
            data.cards.insert(c.card_id, c);
        },
    );

    let mut card_best_rarity: HashMap<i32, i32> = HashMap::new();
    api.query(
        db,
        "SELECT card_id, rarity, skill_set, proper_distance_short, proper_distance_mile, proper_distance_middle, proper_distance_long, \
         proper_running_style_nige, proper_running_style_senko, proper_running_style_sashi, proper_running_style_oikomi, \
         proper_ground_turf, proper_ground_dirt FROM card_rarity_data",
        |sq, stmt| {
            let card_id = sq.col_int(stmt, 0);
            let rarity = sq.col_int(stmt, 1);
            let Some(c) = data.cards.get_mut(&card_id) else {
                return;
            };
            let prev = card_best_rarity.get(&card_id).copied();
            if prev.is_none() || rarity >= prev.unwrap() {
                card_best_rarity.insert(card_id, rarity);
                let skill_set_id = sq.col_int(stmt, 2);
                if let Some(&u_skill) = skill_set_first.get(&skill_set_id) {
                    c.unique_skill_id = u_skill;
                }
                c.proper_short = sq.col_int(stmt, 3);
                c.proper_mile = sq.col_int(stmt, 4);
                c.proper_medium = sq.col_int(stmt, 5);
                c.proper_long = sq.col_int(stmt, 6);
                c.proper_front = sq.col_int(stmt, 7);
                c.proper_pace = sq.col_int(stmt, 8);
                c.proper_late = sq.col_int(stmt, 9);
                c.proper_end = sq.col_int(stmt, 10);
                c.proper_turf = sq.col_int(stmt, 11);
                c.proper_dirt = sq.col_int(stmt, 12);
            }
        },
    );

    api.query(db, "SELECT card_id, rank, skill_id FROM skill_upgrade_description", |sq, stmt| {
        let card_id = sq.col_int(stmt, 0);
        if let Some(c) = data.cards.get_mut(&card_id) {
            c.evolved_skills.push(MasterAwakeningSkill {
                skill_id: sq.col_int(stmt, 2),
                need_rank: sq.col_int(stmt, 1),
            });
        }
    });

    let mut effect_tables: HashMap<i32, Vec<SupportEffectRow>> = HashMap::new();
    api.query(
        db,
        "SELECT id, type, init, limit_lv5, limit_lv10, limit_lv15, limit_lv20, limit_lv25, limit_lv30, limit_lv35, limit_lv40, limit_lv45, limit_lv50 FROM support_card_effect_table",
        |sq, stmt| {
            let id = sq.col_int(stmt, 0);
            effect_tables.entry(id).or_default().push(SupportEffectRow {
                effect_type: sq.col_int(stmt, 1),
                init: sq.col_int(stmt, 2),
                lv5: sq.col_int(stmt, 3),
                lv10: sq.col_int(stmt, 4),
                lv15: sq.col_int(stmt, 5),
                lv20: sq.col_int(stmt, 6),
                lv25: sq.col_int(stmt, 7),
                lv30: sq.col_int(stmt, 8),
                lv35: sq.col_int(stmt, 9),
                lv40: sq.col_int(stmt, 10),
                lv45: sq.col_int(stmt, 11),
                lv50: sq.col_int(stmt, 12),
            });
        },
    );

    let mut unique_effects: HashMap<i32, SupportUniqueEffect> = HashMap::new();
    api.query(
        db,
        "SELECT id, lv, type_0, value_0, value_0_1, value_0_2, value_0_3, value_0_4, \
         type_1, value_1, value_1_1, value_1_2, value_1_3, value_1_4 FROM support_card_unique_effect",
        |sq, stmt| {
            let id = sq.col_int(stmt, 0);
            unique_effects.insert(
                id,
                SupportUniqueEffect {
                    unlock_level: sq.col_int(stmt, 1),
                    type_0: sq.col_int(stmt, 2),
                    value_0: sq.col_int(stmt, 3),
                    value_0_1: sq.col_int(stmt, 4),
                    value_0_2: sq.col_int(stmt, 5),
                    value_0_3: sq.col_int(stmt, 6),
                    value_0_4: sq.col_int(stmt, 7),
                    type_1: sq.col_int(stmt, 8),
                    value_1: sq.col_int(stmt, 9),
                    value_1_1: sq.col_int(stmt, 10),
                    value_1_2: sq.col_int(stmt, 11),
                    value_1_3: sq.col_int(stmt, 12),
                    value_1_4: sq.col_int(stmt, 13),
                },
            );
        },
    );

    let mut support_hints: HashMap<i32, Vec<i32>> = HashMap::new();
    api.query(
        db,
        "SELECT support_card_id, hint_gain_type, hint_value_1 FROM single_mode_hint_gain",
        |sq, stmt| {
            let sc_id = sq.col_int(stmt, 0);
            let gain_type = sq.col_int(stmt, 1);
            let val1 = sq.col_int(stmt, 2);
            if gain_type == 0 && val1 > 0 {
                let list = support_hints.entry(sc_id).or_default();
                if !list.contains(&val1) {
                    list.push(val1);
                }
            }
        },
    );

    api.query(
        db,
        "SELECT id, chara_id, rarity, effect_table_id, unique_effect_id, command_type, command_id, support_card_type, skill_set_id FROM support_card_data",
        |sq, stmt| {
            let sc_id = sq.col_int(stmt, 0);
            let chara_id = sq.col_int(stmt, 1);
            let effect_table_id = sq.col_int(stmt, 3);
            let unique_effect_id = sq.col_int(stmt, 4);
            let chara_name = support_chara_names
                .get(&sc_id)
                .cloned()
                .unwrap_or_else(|| data.get_chara_name(chara_id));
            let sc = MasterSupportCard {
                support_card_id: sc_id,
                chara_id,
                rarity: sq.col_int(stmt, 2),
                effect_table_id,
                unique_effect_id,
                command_type: sq.col_int(stmt, 5),
                command_id: sq.col_int(stmt, 6),
                support_card_type: sq.col_int(stmt, 7),
                skill_set_id: sq.col_int(stmt, 8),
                full_name: support_full_names
                    .get(&sc_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Support #{}", sc_id)),
                title: support_titles.get(&sc_id).cloned().unwrap_or_default(),
                chara_name,
                unique_effect_text: support_unique_texts.get(&sc_id).cloned().unwrap_or_default(),
                effects: effect_tables.get(&effect_table_id).cloned().unwrap_or_default(),
                unique_effect: unique_effects.get(&unique_effect_id).cloned(),
                hint_skill_ids: support_hints.get(&sc_id).cloned().unwrap_or_default(),
                ..Default::default()
            };
            data.support_cards.insert(sc.support_card_id, sc);
        },
    );

    api.query(
        db,
        "SELECT factor_id, factor_group_id, rarity, grade, factor_type FROM succession_factor",
        |sq, stmt| {
            let factor_id = sq.col_int(stmt, 0);
            let f = MasterFactor {
                factor_id,
                factor_group_id: sq.col_int(stmt, 1),
                stars: sq.col_int(stmt, 2),
                grade: sq.col_int(stmt, 3),
                factor_type: sq.col_int(stmt, 4),
                name: factor_names
                    .get(&factor_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Factor #{}", factor_id)),
            };
            data.factors.insert(f.factor_id, f);
        },
    );

    api.query(db, "SELECT relation_type, relation_point FROM succession_relation", |sq, stmt| {
        data.relation_points.insert(sq.col_int(stmt, 0), sq.col_int(stmt, 1));
    });

    api.query(
        db,
        "SELECT relation_type, chara_id FROM succession_relation_member",
        |sq, stmt| {
            let rel_type = sq.col_int(stmt, 0);
            let chara_id = sq.col_int(stmt, 1);
            data.chara_relation_types.entry(chara_id).or_default().push(rel_type);
        },
    );

    let mut scenario_links: HashMap<i32, Vec<i32>> = HashMap::new();
    api.query(db, "SELECT scenario_id, chara_id FROM single_mode_special_chara", |sq, stmt| {
        let sid = sq.col_int(stmt, 0);
        let cid = sq.col_int(stmt, 1);
        let list = scenario_links.entry(sid).or_default();
        if !list.contains(&cid) {
            list.push(cid);
        }
    });

    let mut max_sort = -1;
    let mut latest_sid = 5;
    api.query(
        db,
        "SELECT id, sort_id, max_speed, max_stamina, max_pow, max_guts, max_wiz FROM single_mode_scenario",
        |sq, stmt| {
            let scenario_id = sq.col_int(stmt, 0);
            let sort_id = sq.col_int(stmt, 1);
            let raw_name = scenario_names
                .get(&scenario_id)
                .map(|s| s.replace('\n', " — "))
                .unwrap_or_else(|| format!("Scenario #{}", scenario_id));
            let short_name = scenario_short_name(scenario_id, &raw_name);
            let mut sc = MasterScenario {
                scenario_id,
                sort_id,
                name: raw_name,
                short_name,
                cap_speed: 1200 + sq.col_int(stmt, 2),
                cap_stamina: 1200 + sq.col_int(stmt, 3),
                cap_power: 1200 + sq.col_int(stmt, 4),
                cap_guts: 1200 + sq.col_int(stmt, 5),
                cap_wit: 1200 + sq.col_int(stmt, 6),
                link_chara_ids: scenario_links.get(&scenario_id).cloned().unwrap_or_default(),
                ..Default::default()
            };
            populate_scenario_static_links(&mut sc);
            if sort_id > max_sort {
                max_sort = sort_id;
                latest_sid = scenario_id;
            }
            data.scenarios.insert(scenario_id, sc);
        },
    );

    api.query(
        db,
        "SELECT level, score_rate FROM support_card_team_score_bonus ORDER BY level ASC",
        |sq, stmt| {
            data.support_bonus_milestones.push(SupportBonusMilestone {
                level: sq.col_int(stmt, 0),
                score_rate_bp: sq.col_int(stmt, 1),
            });
        },
    );

    api.query(
        db,
        "SELECT rarity, level, total_exp FROM support_card_level",
        |sq, stmt| {
            data.support_level_exp
                .insert((sq.col_int(stmt, 0), sq.col_int(stmt, 1)), sq.col_int(stmt, 2));
        },
    );

    let mut course_status_map: HashMap<i32, (i32, i32)> = HashMap::new();
    api.query(
        db,
        "SELECT course_set_status_id, target_status_1, target_status_2 FROM race_course_set_status",
        |sq, stmt| {
            course_status_map.insert(sq.col_int(stmt, 0), (sq.col_int(stmt, 1), sq.col_int(stmt, 2)));
        },
    );

    let mut course_rows: Vec<CourseSpec> = Vec::new();
    api.query(
        db,
        "SELECT id, race_track_id, distance, ground, inout, turn, course_set_status_id FROM race_course_set",
        |sq, stmt| {
            let status_id = sq.col_int(stmt, 6);
            let (ts1, ts2) = course_status_map.get(&status_id).copied().unwrap_or((0, 0));
            let dist = sq.col_int(stmt, 2);
            course_rows.push(CourseSpec {
                course_id: sq.col_int(stmt, 0),
                track_id: sq.col_int(stmt, 1),
                distance: dist,
                ground: sq.col_int(stmt, 3),
                inout: sq.col_int(stmt, 4),
                turn: sq.col_int(stmt, 5),
                is_standard_dist: dist % 400 == 0,
                target_status_1: ts1,
                target_status_2: ts2,
            });
        },
    );

    api.query(
        db,
        "SELECT team_rank, team_rank_group, team_min_value, team_max_value FROM team_stadium_rank ORDER BY team_rank ASC",
        |sq, stmt| {
            let tr = sq.col_int(stmt, 0);
            let grp = sq.col_int(stmt, 1);
            let min_v = sq.col_int(stmt, 2);
            let max_v = sq.col_int(stmt, 3);
            data.team_ranks.push(TeamRankRow {
                team_rank: tr,
                team_rank_group: grp,
                min_value: min_v,
                max_value: max_v,
                label: team_rank_label(tr, grp),
            });
        },
    );

    api.close(db);

    compute_skill_sp_chains(&mut data);
    compute_track_pools(&mut data, &course_rows);
    if data.support_bonus_milestones.is_empty() {
        seed_default_support_bonus_milestones(&mut data);
    }

    if data.scenarios.is_empty() {
        seed_fallback_scenarios(&mut data);
    } else {
        data.latest_scenario_id = latest_sid;
        for sc in data.scenarios.values_mut() {
            sc.is_latest = sc.scenario_id == latest_sid;
        }
    }

    seed_embedded_event_skills(&mut data);
    seed_curated_fallbacks(&mut data);
    data.is_loaded = true;
    data.load_message = i18n::tf(
        "master.loaded_summary",
        &[
            &data.cards.len().to_string(),
            &data.support_cards.len().to_string(),
            &data.skills.len().to_string(),
            &data.factors.len().to_string(),
            &data.scenarios.len().to_string(),
        ],
    );
    data
}

pub fn team_rank_label(team_rank: i32, group: i32) -> String {
    match group {
        1 => "G".to_string(),
        2 => match team_rank - 2 {
            0 => "E".to_string(),
            n => format!("E{}", n),
        },
        3 => match team_rank - 6 {
            0 => "D".to_string(),
            n => format!("D{}", n),
        },
        4 => match team_rank - 10 {
            0 => "C".to_string(),
            n => format!("C{}", n),
        },
        5 => match team_rank - 14 {
            0 => "B".to_string(),
            n => format!("B{}", n),
        },
        6 => match team_rank - 18 {
            0 => "A".to_string(),
            n => format!("A{}", n),
        },
        7 => match team_rank - 24 {
            0 => "S".to_string(),
            n => format!("S{}", n),
        },
        8 => match team_rank - 30 {
            0 => "SS".to_string(),
            n => format!("SS{}", n),
        },
        9 => match team_rank - 36 {
            0 => "UG".to_string(),
            n => format!("UG{}", n),
        },
        10 => match team_rank - 46 {
            0 => "UF".to_string(),
            n => format!("UF{}", n),
        },
        11 => match team_rank - 56 {
            0 => "UE".to_string(),
            n => format!("UE{}", n),
        },
        12 => match team_rank - 66 {
            0 => "UD".to_string(),
            n => format!("UD{}", n),
        },
        _ => format!("Rank {}", team_rank),
    }
}

pub fn scenario_short_name(id: i32, raw_name: &str) -> String {
    match id {
        1 => "URA Finale".to_string(),
        2 => "Unity Cup".to_string(),
        3 => "Our Grand Concert".to_string(),
        4 => "Trackblazer".to_string(),
        5 => "Grand Masters".to_string(),
        _ => {
            if raw_name.is_empty() {
                i18n::tf("master.scenario_fallback", &[&id.to_string()])
            } else {
                raw_name.to_string()
            }
        }
    }
}

fn populate_scenario_static_links(sc: &mut MasterScenario) {
    match sc.scenario_id {
        1 => {
            for cid in [9001, 9004] {
                if !sc.link_chara_ids.contains(&cid) {
                    sc.link_chara_ids.push(cid);
                }
            }
            sc.link_support_card_ids.extend([30021, 10021, 20021, 10022]);
        }
        2 => {
            if !sc.link_chara_ids.contains(&9006) {
                sc.link_chara_ids.push(9006);
            }
            sc.link_support_card_ids.extend([30036, 10060]);
        }
        3 => {
            if !sc.link_chara_ids.contains(&9008) {
                sc.link_chara_ids.push(9008);
            }
            sc.link_support_card_ids.extend([30052, 10083]);
        }
        5 => {
            if !sc.link_chara_ids.contains(&9040) {
                sc.link_chara_ids.push(9040);
            }
            sc.link_support_card_ids.push(30137);
        }
        _ => {}
    }
}

fn seed_fallback_scenarios(data: &mut MasterData) {
    let defs = [
        [1, 1, 1400, 1400, 1400, 1400, 1400],
        [2, 2, 1300, 1300, 1300, 1300, 1800],
        [3, 4, 1600, 1300, 1300, 1500, 1300],
        [4, 3, 1200, 1900, 1200, 1200, 1500],
        [5, 5, 1500, 1400, 1500, 1300, 1300],
    ];
    for d in defs {
        let short_name = scenario_short_name(d[0], "");
        let mut sc = MasterScenario {
            scenario_id: d[0],
            sort_id: d[1],
            name: short_name.clone(),
            short_name,
            cap_speed: d[2],
            cap_stamina: d[3],
            cap_power: d[4],
            cap_guts: d[5],
            cap_wit: d[6],
            is_latest: d[0] == 5,
            ..Default::default()
        };
        populate_scenario_static_links(&mut sc);
        data.scenarios.insert(sc.scenario_id, sc);
    }
    data.latest_scenario_id = 5;
}

fn seed_embedded_event_skills(data: &mut MasterData) {
    let Ok(map) = serde_json::from_str::<HashMap<String, Vec<i32>>>(EMBEDDED_EVENT_SKILLS_JSON) else {
        return;
    };
    for (id_str, skill_ids) in map {
        let Ok(sc_id) = id_str.parse::<i32>() else { continue };
        let Some(sc) = data.support_cards.get_mut(&sc_id) else {
            continue;
        };
        for sk_id in skill_ids {
            if sk_id > 0 && data.skills.contains_key(&sk_id) && !sc.event_skill_ids.contains(&sk_id) {
                sc.event_skill_ids.push(sk_id);
            }
        }
    }
}

fn seed_curated_fallbacks(data: &mut MasterData) {
    // Zero curated_meta_bonus: all support cards are evaluated from first-principles stats & real skill values
    apply_curated(data, 30028, 0.0, "curated.30028", &[200331]);
    apply_curated(data, 30016, 0.0, "curated.30016", &[200351]);
    apply_curated(data, 30010, 0.0, "curated.30010", &[200581]);
    apply_curated(data, 30025, 0.0, "Special Week Speed SSR, Gourmand (Pace recovery)", &[200591]);
    apply_curated(data, 30021, 0.0, "curated.30021", &[200431]);
    apply_curated(data, 30009, 0.0, "curated.30009", &[]);
    apply_curated(data, 30011, 0.0, "curated.30011", &[]);
    apply_curated(data, 30036, 0.0, "curated.30036", &[]);
    apply_curated(data, 30052, 0.0, "curated.30052", &[]);
    apply_curated(data, 30078, 0.0, "Matikanefukukitaru Speed SSR", &[]);
    apply_curated(data, 30086, 0.0, "curated.30086", &[]);
    apply_curated(data, 30097, 0.0, "Mr. C.B. Wit SSR", &[]);
    apply_curated(data, 30101, 0.0, "Agnes Tachyon Speed SSR", &[]);
    apply_curated(data, 30107, 0.0, "curated.30107", &[]);
    apply_curated(data, 30134, 0.0, "curated.30134", &[]);
    apply_curated(data, 30137, 0.0, "curated.30137", &[]);
}

fn seed_default_support_bonus_milestones(data: &mut MasterData) {
    for (level, score_rate_bp) in [(20, 1), (25, 2), (30, 2), (35, 2), (40, 3), (45, 5), (50, 5)] {
        data.support_bonus_milestones
            .push(SupportBonusMilestone { level, score_rate_bp });
    }
}

fn compute_skill_sp_chains(data: &mut MasterData) {
    let mut by_group: HashMap<i32, HashMap<i32, (i32, i32)>> = HashMap::new();
    for s in data.skills.values() {
        if s.group_id > 0 && s.group_rate >= 1 {
            let grp = by_group.entry(s.group_id).or_default();
            let replace = match grp.get(&s.group_rate) {
                None => true,
                Some(&(prev_id, prev_sp)) => {
                    (prev_sp <= 0 && s.base_sp_cost > 0) || (prev_sp == s.base_sp_cost && s.skill_id < prev_id)
                }
            };
            if replace {
                grp.insert(s.group_rate, (s.skill_id, s.base_sp_cost));
            }
        }
    }

    for s in data.skills.values_mut() {
        if (10000..200000).contains(&s.skill_id) && (3..=5).contains(&s.rarity) {
            s.base_sp_cost = 0;
            s.total_sp_cost = 0;
            continue;
        }
        if s.group_id > 0 && s.group_rate >= 1 {
            if let Some(grp) = by_group.get(&s.group_id) {
                let mut total = 0;
                for r in 1..=s.group_rate {
                    if let Some(&(_, cost)) = grp.get(&r) {
                        total += cost;
                    }
                }
                s.total_sp_cost = if total > 0 { total } else { s.base_sp_cost };
                if s.group_rate > 1 {
                    if let Some(&(pid, _)) = grp.get(&(s.group_rate - 1)) {
                        s.prereq_skill_id = pid;
                    }
                }
            } else {
                s.total_sp_cost = s.base_sp_cost;
            }
        } else {
            s.total_sp_cost = s.base_sp_cost;
        }
    }

    let mut evo_mappings: Vec<(i32, i32)> = Vec::new();
    for mc in data.cards.values() {
        for ev in &mc.evolved_skills {
            let matching_gold = mc
                .awakening_skills
                .iter()
                .find(|aw| {
                    aw.need_rank == ev.need_rank
                        && data.skills.get(&aw.skill_id).is_some_and(|s| s.rarity == 2)
                })
                .or_else(|| {
                    mc.awakening_skills
                        .iter()
                        .find(|aw| aw.need_rank == ev.need_rank)
                });
            if let Some(aw) = matching_gold {
                evo_mappings.push((ev.skill_id, aw.skill_id));
            }
        }
    }
    for (evo_id, gold_id) in evo_mappings {
        data.evolved_base_gold_id.insert(evo_id, gold_id);
        let (base_sp, total_sp) = data
            .skills
            .get(&gold_id)
            .map(|g| (g.base_sp_cost, g.total_sp_cost))
            .unwrap_or((0, 0));
        if let Some(es) = data.skills.get_mut(&evo_id) {
            if es.base_sp_cost == 0 {
                es.base_sp_cost = base_sp;
            }
            if total_sp > 0 {
                es.total_sp_cost = total_sp;
            }
        }
    }
}

fn compute_track_pools(data: &mut MasterData, rows: &[CourseSpec]) {
    let mut tt_buckets: [Vec<CourseSpec>; 5] = Default::default();
    let mut all_buckets: [Vec<CourseSpec>; 5] = Default::default();
    let mut tt_dirt_all: Vec<CourseSpec> = Vec::new();
    let mut dirt_all: Vec<CourseSpec> = Vec::new();

    for c in rows {
        let is_jra_turf = c.ground == 1 && (10001..=10010).contains(&c.track_id);
        let is_tt_dirt = c.ground == 2 && ((10001..=10010).contains(&c.track_id) || c.track_id == 10101);
        if c.ground == 1 {
            let cat = if c.distance <= 1400 {
                0
            } else if c.distance <= 1800 {
                1
            } else if c.distance <= 2400 {
                2
            } else {
                3
            };
            all_buckets[cat].push(c.clone());
            if is_jra_turf {
                tt_buckets[cat].push(c.clone());
            }
        } else if c.ground == 2 {
            dirt_all.push(c.clone());
            if is_tt_dirt {
                tt_dirt_all.push(c.clone());
            }
            if (1500..=1900).contains(&c.distance) {
                all_buckets[4].push(c.clone());
                if is_tt_dirt {
                    tt_buckets[4].push(c.clone());
                }
            }
        }
    }
    if tt_buckets[4].is_empty() {
        tt_buckets[4] = tt_dirt_all;
    }
    if all_buckets[4].is_empty() {
        all_buckets[4] = dirt_all;
    }

    let defaults = [
        (0.68, 0.24, 0.08, 0.52, 1200.0),
        (0.60, 0.40, 0.0, 1.0, 1600.0),
        (0.58, 0.42, 0.0, 0.72, 2100.0),
        (0.84, 0.16, 0.0, 0.45, 2900.0),
        (0.50, 0.50, 0.0, 0.85, 1650.0),
    ];

    for cat in 0..5 {
        let list = if !tt_buckets[cat].is_empty() {
            &tt_buckets[cat]
        } else {
            &all_buckets[cat]
        };
        if list.is_empty() {
            let (r, l, s, std_r, avg_d) = defaults[cat];
            data.track_pools[cat] = TrackPoolStats {
                total_courses: 0,
                right_ratio: r,
                left_ratio: l,
                straight_ratio: s,
                standard_dist_ratio: std_r,
                track_ratios: HashMap::new(),
                avg_distance: avg_d,
                courses: Vec::new(),
            };
            continue;
        }
        let n = list.len() as f64;
        let mut right_cnt = 0;
        let mut left_cnt = 0;
        let mut straight_cnt = 0;
        let mut std_cnt = 0;
        let mut dist_sum = 0_i64;
        let mut track_counts: HashMap<i32, i32> = HashMap::new();
        for c in list {
            if c.turn == 1 {
                right_cnt += 1;
            } else if c.turn == 2 {
                left_cnt += 1;
            } else if c.turn == 4 {
                straight_cnt += 1;
            }
            if c.is_standard_dist {
                std_cnt += 1;
            }
            dist_sum += c.distance as i64;
            *track_counts.entry(c.track_id).or_insert(0) += 1;
        }
        let track_ratios = track_counts
            .into_iter()
            .map(|(tid, cnt)| (tid, (cnt as f64) / n))
            .collect();
        data.track_pools[cat] = TrackPoolStats {
            total_courses: list.len() as i32,
            right_ratio: (right_cnt as f64) / n,
            left_ratio: (left_cnt as f64) / n,
            straight_ratio: (straight_cnt as f64) / n,
            standard_dist_ratio: (std_cnt as f64) / n,
            track_ratios,
            avg_distance: (dist_sum as f64) / n,
            courses: list.clone(),
        };
    }
}

fn apply_curated(data: &mut MasterData, sc_id: i32, bonus: f64, note: &str, event_skills: &[i32]) {
    let Some(sc) = data.support_cards.get_mut(&sc_id) else {
        return;
    };
    sc.curated_meta_bonus = bonus;
    sc.curated_role_note = note.to_string();
    for &sk in event_skills {
        if !sc.event_skill_ids.contains(&sk) {
            sc.event_skill_ids.push(sk);
        }
    }
}

pub fn interpolate_effect_row(row: &SupportEffectRow, level: i32) -> i32 {
    let vals = [
        row.init, row.lv5, row.lv10, row.lv15, row.lv20, row.lv25, row.lv30, row.lv35, row.lv40, row.lv45, row.lv50,
    ];
    let mut prev_idx: Option<usize> = None;
    let mut next_idx: Option<usize> = None;
    for i in 0..MILESTONE_LEVELS.len() {
        if vals[i] < 0 {
            continue;
        }
        if MILESTONE_LEVELS[i] <= level {
            prev_idx = Some(i);
        } else if next_idx.is_none() {
            next_idx = Some(i);
        }
    }
    let Some(pi) = prev_idx else {
        return 0;
    };
    if MILESTONE_LEVELS[pi] == level || next_idx.is_none() {
        return vals[pi];
    }
    let ni = next_idx.unwrap();
    let lv_low = MILESTONE_LEVELS[pi] as f64;
    let lv_high = MILESTONE_LEVELS[ni] as f64;
    let v_low = vals[pi] as f64;
    let v_high = vals[ni] as f64;
    let t = (level as f64 - lv_low) / (lv_high - lv_low);
    (v_low + (v_high - v_low) * t).floor() as i32
}

pub fn compute_support_effects(card: &MasterSupportCard, level: i32) -> ComputedSupportStats {
    let mut stats = ComputedSupportStats::default();
    for row in &card.effects {
        let val = interpolate_effect_row(row, level);
        add_effect(&mut stats, row.effect_type, val);
    }
    if let Some(uq) = &card.unique_effect {
        if level >= uq.unlock_level {
            apply_unique_effect_slot(
                &mut stats,
                uq.type_0,
                uq.value_0,
                uq.value_0_1,
                uq.value_0_2,
                uq.value_0_3,
                uq.value_0_4,
            );
            apply_unique_effect_slot(
                &mut stats,
                uq.type_1,
                uq.value_1,
                uq.value_1_1,
                uq.value_1_2,
                uq.value_1_3,
                uq.value_1_4,
            );
        }
    }
    stats
}

fn apply_unique_effect_slot(
    s: &mut ComputedSupportStats,
    typ: i32,
    v0: i32,
    v1: i32,
    v2: i32,
    v3: i32,
    v4: i32,
) {
    if typ <= 0 {
        return;
    }
    if typ < 100 {
        add_effect(s, typ, v0);
        return;
    }
    match typ {
        101 => {
            if v1 > 0 && v2 != 0 {
                add_effect_f(s, v1, (v2 as f64) * 0.78);
            }
            if v3 > 0 && v4 != 0 {
                add_effect_f(s, v3, (v4 as f64) * 0.78);
            } else if v3 > 0 && v2 != 0 {
                add_effect_f(s, v3, (v2 as f64) * 0.78);
            }
        }
        102 => s.training_eff += (v1 as f64) * 0.50,
        103 => s.training_eff += (v1 as f64) * 0.45,
        104 => s.training_eff += (v1 as f64) * 0.70,
        106 => {
            if v1 > 0 && v2 != 0 {
                let stacks = v0.max(1).min(5) as f64;
                add_effect_f(s, v1, stacks * (v2 as f64) * 0.65);
            }
        }
        107 => {
            let eff_t = if v1 > 0 && v1 <= 30 { v1 } else { 1 };
            add_effect_f(s, eff_t, (v2.max(10) as f64) * 0.45);
        }
        108 => s.training_eff += 8.0,
        109 => s.training_eff += 10.0,
        110 => s.training_eff += (v1.max(3) as f64) * 1.8,
        111 => s.training_eff += (v1.max(3) as f64) * 2.8,
        113 => s.training_eff += 6.0,
        114 => s.training_eff += 10.0,
        115 => s.initial_friendship += (v1.max(5) as f64) * 2.0,
        116 => {
            if v1 > 0 && v2 != 0 && v3 > 0 {
                add_effect_f(s, v1, (v2 as f64) * (v3.min(5) as f64) * 0.80);
            }
        }
        _ => {}
    }
}

fn add_effect(s: &mut ComputedSupportStats, typ: i32, val: i32) {
    add_effect_f(s, typ, val as f64);
}

fn add_effect_f(s: &mut ComputedSupportStats, typ: i32, v: f64) {
    match typ {
        1 => s.friendship_bonus += v,
        2 => s.mood_effect += v,
        3 => s.speed_bonus += v,
        4 => s.stamina_bonus += v,
        5 => s.power_bonus += v,
        6 => s.guts_bonus += v,
        7 => s.wit_bonus += v,
        8 => s.training_eff += v,
        9 => s.init_speed += v,
        10 => s.init_stamina += v,
        11 => s.init_power += v,
        12 => s.init_guts += v,
        13 => s.init_wit += v,
        14 => s.initial_friendship += v,
        15 => s.race_bonus += v,
        16 => s.fan_bonus += v,
        17 => s.hint_levels += v,
        18 => s.hint_freq += v,
        19 => s.specialty_priority += v,
        25 => s.event_recovery += v,
        27 => s.failure_protection += v,
        28 => s.energy_cost_red += v,
        30 => s.skill_point_bonus += v,
        31 => s.wit_friend_recovery += v,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    #[test]
    fn find_master_db_picks_newest_file_over_stale_copy() {
        let tmp = std::env::temp_dir().join(format!("umabest_mdb_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let old_file = tmp.join("old_master.mdb");
        let new_file = tmp.join("new_master.mdb");
        {
            let f_old = fs::File::create(&old_file).unwrap();
            let _ = f_old.set_modified(SystemTime::now() - Duration::from_secs(3600));
            let f_new = fs::File::create(&new_file).unwrap();
            let _ = f_new.set_modified(SystemTime::now());
        }

        let picked = select_newest_existing_file(vec![old_file.clone(), new_file.clone()]);
        assert_eq!(picked, Some(new_file.clone()));

        // Explicit configured path always takes priority over newest auto-discovery
        let explicit = find_master_db_path(&old_file.to_string_lossy(), &tmp);
        assert_eq!(explicit, Some(old_file));

        let _ = fs::remove_dir_all(&tmp);
    }
}
