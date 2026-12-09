use crate::models::*;
use crate::skill_desc::{format_conditions, format_effects, get_skill_type_label};
use crate::skill_eval::parse_skill_compat;
use crate::sqlite_native::{prepare_safe_copy, SqliteApi};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

const MILESTONE_LEVELS: [i32; 11] = [1, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50];

pub fn find_master_db_path(configured_path: &str, app_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if !configured_path.trim().is_empty() {
        candidates.push(PathBuf::from(configured_path.trim()));
    }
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

    candidates.into_iter().find(|p| p.is_file())
}

pub fn load_master_db(configured_path: &str, app_dir: &Path) -> MasterData {
    let mut data = MasterData {
        latest_scenario_id: 5,
        ..Default::default()
    };

    let resolved = find_master_db_path(configured_path, app_dir);
    let Some(resolved_path) = resolved else {
        data.is_loaded = false;
        data.load_message =
            "master.mdb не найден. Укажите путь в настройках (или запустите Steam-версию игры хотя бы раз).".to_string();
        seed_fallback_scenarios(&mut data);
        seed_curated_fallbacks(&mut data);
        return data;
    };

    data.master_path = resolved_path.to_string_lossy().into_owned();

    let cached_copy = match prepare_safe_copy(&resolved_path) {
        Ok(p) => p,
        Err(e) => {
            data.is_loaded = false;
            data.load_message = format!("Ошибка доступа к master.mdb: {}", e);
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
            data.load_message = format!("Не удалось открыть master.mdb: {}", e);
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
        "SELECT id, rarity, group_id, grade_value, skill_category, precondition_1, condition_1, condition_2, icon_id, \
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
                grade_value: sq.col_int(stmt, 3),
                skill_category: sq.col_int(stmt, 4),
                precondition_1: sq.read_utf8(stmt, 5),
                condition_1: sq.read_utf8(stmt, 6),
                condition_2: sq.read_utf8(stmt, 7),
                icon_id: sq.col_int(stmt, 8),
                float_ability_time_1: sq.col_int(stmt, 9),
                ability_type_1_1: sq.col_int(stmt, 10),
                float_ability_value_1_1: sq.col_int(stmt, 11),
                target_type_1_1: sq.col_int(stmt, 12),
                ability_type_1_2: sq.col_int(stmt, 13),
                float_ability_value_1_2: sq.col_int(stmt, 14),
                target_type_1_2: sq.col_int(stmt, 15),
                ability_type_1_3: sq.col_int(stmt, 16),
                float_ability_value_1_3: sq.col_int(stmt, 17),
                target_type_1_3: sq.col_int(stmt, 18),
                float_ability_time_2: sq.col_int(stmt, 19),
                ability_type_2_1: sq.col_int(stmt, 20),
                float_ability_value_2_1: sq.col_int(stmt, 21),
                target_type_2_1: sq.col_int(stmt, 22),
                name: skill_names.get(&skill_id).cloned().unwrap_or_else(|| format!("Skill #{}", skill_id)),
                description: skill_descs.get(&skill_id).cloned().unwrap_or_default(),
                ..Default::default()
            };
            parse_skill_compat(&mut s);
            s.cached_skill_type_label = get_skill_type_label(&s);
            s.cached_effects_text = format_effects(&s);
            s.cached_conditions_text = format_conditions(&s);
            data.skills.insert(s.skill_id, s);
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
        "SELECT id, lv, type_0, value_0, type_1, value_1 FROM support_card_unique_effect",
        |sq, stmt| {
            let id = sq.col_int(stmt, 0);
            unique_effects.insert(
                id,
                SupportUniqueEffect {
                    unlock_level: sq.col_int(stmt, 1),
                    type_0: sq.col_int(stmt, 2),
                    value_0: sq.col_int(stmt, 3),
                    type_1: sq.col_int(stmt, 4),
                    value_1: sq.col_int(stmt, 5),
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

    api.close(db);

    if data.scenarios.is_empty() {
        seed_fallback_scenarios(&mut data);
    } else {
        data.latest_scenario_id = latest_sid;
        for sc in data.scenarios.values_mut() {
            sc.is_latest = sc.scenario_id == latest_sid;
        }
    }

    seed_curated_fallbacks(&mut data);
    data.is_loaded = true;
    data.load_message = format!(
        "master.mdb загружен: {} карт персов, {} карт поддержки, {} скиллов, {} факторов, {} сценариев",
        data.cards.len(),
        data.support_cards.len(),
        data.skills.len(),
        data.factors.len(),
        data.scenarios.len()
    );
    data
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
                format!("Сценарий #{}", id)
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

fn seed_curated_fallbacks(data: &mut MasterData) {
    apply_curated(data, 30028, 22.0, "Топ Speed-карта, Professor of Curvature, макс. Specialty Priority", &[200331]);
    apply_curated(data, 30016, 20.0, "Лучший Stamina SSR, Swinging Maestro (Gold Recovery для Med/Long)", &[200351]);
    apply_curated(data, 30010, 20.0, "Топ Wit SSR, Speed Star (Pace/TT)", &[200581]);
    apply_curated(data, 30025, 10.0, "Special Week Speed SSR, Gourmand (Pace recovery)", &[200591]);
    apply_curated(data, 30001, 10.0, "Suzuka Speed, Concentration / Left-Handed", &[200461]);
    apply_curated(data, 30021, 10.0, "Tazuna Pal (URA Link), Concentration + энергия/снятие дебаффов", &[200461]);
    apply_curated(data, 30009, 12.0, "Biko Pegasus Speed, высокий Training Effectiveness", &[]);
    apply_curated(data, 30011, 11.0, "Sakura Bakushin O Speed, Sprint/Front буст", &[]);
    apply_curated(data, 30036, 10.0, "Riko Kashimoto Pal (Unity Cup Link), стабильность/стамина", &[]);
    apply_curated(data, 30040, 14.0, "Nice Nature Wit, On Your Left! + 15% Race Bonus", &[]);
    apply_curated(data, 30052, 12.0, "Light Hello Pal (Grand Live Link), Skill Pt и музыкальные статы", &[]);
    apply_curated(data, 30086, 17.0, "Narita Top Road Speed, высокий Race/Training бонус (топ MANT/GM)", &[]);
    apply_curated(data, 30107, 17.0, "Maruzensky Speed SSR, Top Runner / Front скиллы", &[]);
    apply_curated(data, 30134, 20.0, "Mejiro Ramonu Wit SSR, топ Training Eff & скиллы", &[]);
    apply_curated(data, 30137, 14.0, "Progenitors and Guides Group (Grandmasters Link), фрагменты богинь", &[]);
    apply_curated(data, 30145, 16.0, "Agnes Tachyon Speed SSR", &[]);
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
            if uq.type_0 > 0 {
                add_effect(&mut stats, uq.type_0, uq.value_0);
            }
            if uq.type_1 > 0 {
                add_effect(&mut stats, uq.type_1, uq.value_1);
            }
        }
    }
    stats
}

fn add_effect(s: &mut ComputedSupportStats, typ: i32, val: i32) {
    let v = val as f64;
    match typ {
        1 => s.friendship_bonus += v,
        2 => s.mood_effect += v,
        3 => s.speed_bonus += v,
        4 => s.stamina_bonus += v,
        5 => s.power_bonus += v,
        6 => s.guts_bonus += v,
        7 => s.wit_bonus += v,
        8 => s.training_eff += v,
        14 => s.initial_friendship += v,
        15 => s.race_bonus += v,
        16 => s.fan_bonus += v,
        17 => s.hint_levels += v,
        18 => s.hint_freq += v,
        19 => s.specialty_priority += v,
        30 => s.skill_point_bonus += v,
        _ => {}
    }
}
