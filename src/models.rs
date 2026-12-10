#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const CATEGORY_IDS: [&str; 5] = ["sprint", "mile", "medium", "long", "dirt"];
pub const CATEGORY_NAMES_EN: [&str; 5] = ["Sprint", "Mile", "Medium", "Long", "Dirt"];
pub const STYLE_IDS: [i32; 4] = [1, 2, 3, 4];

pub fn style_name_en(style_id: i32) -> &'static str {
    match style_id {
        1 => "Front",
        2 => "Pace",
        3 => "Late",
        4 => "End",
        _ => "",
    }
}

pub fn aptitude_letter(rank: i32) -> &'static str {
    if rank >= 8 {
        "S"
    } else if rank == 7 {
        "A"
    } else if rank == 6 {
        "B"
    } else if rank == 5 {
        "C"
    } else if rank == 4 {
        "D"
    } else if rank == 3 {
        "E"
    } else if rank == 2 {
        "F"
    } else {
        "G"
    }
}

pub fn support_type_name(support_card_type: i32, command_id: i32) -> &'static str {
    if support_card_type == 2 {
        return "Pal";
    }
    if support_card_type == 3 {
        return "Group";
    }
    match command_id {
        101 => "Speed",
        105 => "Stamina",
        102 => "Power",
        103 => "Guts",
        106 => "Wit",
        _ => "Other",
    }
}

pub fn rarity_label(rarity: i32) -> &'static str {
    if rarity == 3 {
        "SSR"
    } else if rarity == 2 {
        "SR"
    } else {
        "R"
    }
}

pub fn max_level_for_support(rarity: i32, lb: i32) -> i32 {
    let clamped = lb.clamp(0, 4);
    if rarity == 3 {
        30 + clamped * 5
    } else if rarity == 2 {
        25 + clamped * 5
    } else {
        20 + clamped * 5
    }
}

#[derive(Clone, Debug, Default)]
pub struct MasterScenario {
    pub scenario_id: i32,
    pub sort_id: i32,
    pub name: String,
    pub short_name: String,
    pub cap_speed: i32,
    pub cap_stamina: i32,
    pub cap_power: i32,
    pub cap_guts: i32,
    pub cap_wit: i32,
    pub is_latest: bool,
    pub link_chara_ids: Vec<i32>,
    pub link_support_card_ids: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct MasterSkill {
    pub skill_id: i32,
    pub name: String,
    pub description: String,
    pub rarity: i32,
    pub group_id: i32,
    pub group_rate: i32,
    pub grade_value: i32,
    pub skill_category: i32,
    pub base_sp_cost: i32,
    pub total_sp_cost: i32,
    pub prereq_skill_id: i32,
    pub precondition_1: String,
    pub condition_1: String,
    pub condition_2: String,
    pub icon_id: i32,
    pub float_ability_time_1: i32,
    pub ability_type_1_1: i32,
    pub float_ability_value_1_1: i32,
    pub target_type_1_1: i32,
    pub ability_type_1_2: i32,
    pub float_ability_value_1_2: i32,
    pub target_type_1_2: i32,
    pub ability_type_1_3: i32,
    pub float_ability_value_1_3: i32,
    pub target_type_1_3: i32,
    pub float_ability_time_2: i32,
    pub ability_type_2_1: i32,
    pub float_ability_value_2_1: i32,
    pub target_type_2_1: i32,
    pub req_distance_type: i32,
    pub req_ground_type: i32,
    pub req_running_style: i32,
}

#[derive(Clone, Debug, Default)]
pub struct MasterFactor {
    pub factor_id: i32,
    pub factor_group_id: i32,
    pub stars: i32,
    pub grade: i32,
    pub factor_type: i32,
    pub name: String,
}

impl MasterFactor {
    pub fn color_group(&self) -> &'static str {
        match self.factor_type {
            1 => "blue",
            2 => "pink",
            3 => "green",
            _ => "white",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MasterAwakeningSkill {
    pub skill_id: i32,
    pub need_rank: i32,
}

#[derive(Clone, Debug, Default)]
pub struct MasterCard {
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub card_title: String,
    pub chara_name: String,
    pub default_rarity: i32,
    pub talent_speed: i32,
    pub talent_stamina: i32,
    pub talent_pow: i32,
    pub talent_guts: i32,
    pub talent_wiz: i32,
    pub default_running_style: i32,
    pub unique_skill_id: i32,
    pub proper_turf: i32,
    pub proper_dirt: i32,
    pub proper_short: i32,
    pub proper_mile: i32,
    pub proper_medium: i32,
    pub proper_long: i32,
    pub proper_front: i32,
    pub proper_pace: i32,
    pub proper_late: i32,
    pub proper_end: i32,
    pub awakening_skills: Vec<MasterAwakeningSkill>,
    pub evolved_skills: Vec<MasterAwakeningSkill>,
}

impl MasterCard {
    pub fn get_distance_aptitude(&self, cat_index: usize) -> i32 {
        match cat_index {
            0 => self.proper_short,
            1 => self.proper_mile,
            2 => self.proper_medium,
            3 => self.proper_long,
            _ => self.proper_mile,
        }
    }

    pub fn get_surface_aptitude(&self, cat_index: usize) -> i32 {
        if cat_index == 4 {
            self.proper_dirt
        } else {
            self.proper_turf
        }
    }

    pub fn get_style_aptitude(&self, style_id: i32) -> i32 {
        match style_id {
            1 => self.proper_front,
            2 => self.proper_pace,
            3 => self.proper_late,
            4 => self.proper_end,
            _ => 1,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SupportEffectRow {
    pub effect_type: i32,
    pub init: i32,
    pub lv5: i32,
    pub lv10: i32,
    pub lv15: i32,
    pub lv20: i32,
    pub lv25: i32,
    pub lv30: i32,
    pub lv35: i32,
    pub lv40: i32,
    pub lv45: i32,
    pub lv50: i32,
}

#[derive(Clone, Debug, Default)]
pub struct SupportUniqueEffect {
    pub unlock_level: i32,
    pub type_0: i32,
    pub value_0: i32,
    pub value_0_1: i32,
    pub value_0_2: i32,
    pub value_0_3: i32,
    pub value_0_4: i32,
    pub type_1: i32,
    pub value_1: i32,
    pub value_1_1: i32,
    pub value_1_2: i32,
    pub value_1_3: i32,
    pub value_1_4: i32,
}

#[derive(Clone, Debug, Default)]
pub struct MasterSupportCard {
    pub support_card_id: i32,
    pub chara_id: i32,
    pub rarity: i32,
    pub command_type: i32,
    pub command_id: i32,
    pub support_card_type: i32,
    pub effect_table_id: i32,
    pub unique_effect_id: i32,
    pub skill_set_id: i32,
    pub full_name: String,
    pub title: String,
    pub chara_name: String,
    pub unique_effect_text: String,
    pub effects: Vec<SupportEffectRow>,
    pub unique_effect: Option<SupportUniqueEffect>,
    pub hint_skill_ids: Vec<i32>,
    pub event_skill_ids: Vec<i32>,
    pub curated_meta_bonus: f64,
    pub curated_role_note: String,
}

impl MasterSupportCard {
    pub fn type_name(&self) -> &'static str {
        support_type_name(self.support_card_type, self.command_id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ComputedSupportStats {
    pub friendship_bonus: f64,
    pub mood_effect: f64,
    pub speed_bonus: f64,
    pub stamina_bonus: f64,
    pub power_bonus: f64,
    pub guts_bonus: f64,
    pub wit_bonus: f64,
    pub training_eff: f64,
    pub init_speed: f64,
    pub init_stamina: f64,
    pub init_power: f64,
    pub init_guts: f64,
    pub init_wit: f64,
    pub initial_friendship: f64,
    pub race_bonus: f64,
    pub fan_bonus: f64,
    pub hint_levels: f64,
    pub hint_freq: f64,
    pub specialty_priority: f64,
    pub event_recovery: f64,
    pub failure_protection: f64,
    pub energy_cost_red: f64,
    pub skill_point_bonus: f64,
    pub wit_friend_recovery: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CourseSpec {
    pub course_id: i32,
    pub track_id: i32,
    pub distance: i32,
    pub ground: i32,
    pub inout: i32,
    pub turn: i32,
    pub is_standard_dist: bool,
    pub target_status_1: i32,
    pub target_status_2: i32,
}

pub fn default_course_specs(cat_index: usize) -> Vec<CourseSpec> {
    let dists: &[i32] = match cat_index {
        0 => &[1200, 1400],
        1 => &[1600, 1800],
        2 => &[2000, 2200, 2400],
        3 => &[2500, 2600, 3000, 3200, 3600],
        _ => &[1600, 1700, 1800],
    };
    let ground = if cat_index == 4 { 2 } else { 1 };
    dists
        .iter()
        .enumerate()
        .map(|(i, &d)| CourseSpec {
            course_id: (cat_index as i32) * 100 + (i as i32),
            track_id: if cat_index == 4 { 10101 } else { 10006 },
            distance: d,
            ground,
            inout: 1,
            turn: if i % 2 == 0 { 1 } else { 2 },
            is_standard_dist: d % 400 == 0,
            target_status_1: 0,
            target_status_2: 0,
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct TrackPoolStats {
    pub total_courses: i32,
    pub right_ratio: f64,
    pub left_ratio: f64,
    pub straight_ratio: f64,
    pub standard_dist_ratio: f64,
    pub track_ratios: HashMap<i32, f64>,
    pub avg_distance: f64,
    pub courses: Vec<CourseSpec>,
}

#[derive(Clone, Debug, Default)]
pub struct SupportBonusMilestone {
    pub level: i32,
    pub score_rate_bp: i32,
}

#[derive(Clone, Debug, Default)]
pub struct TeamRankRow {
    pub team_rank: i32,
    pub team_rank_group: i32,
    pub min_value: i32,
    pub max_value: i32,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct MasterData {
    pub is_loaded: bool,
    pub master_path: String,
    pub load_message: String,
    pub chara_names: HashMap<i32, String>,
    pub cards: HashMap<i32, MasterCard>,
    pub support_cards: HashMap<i32, MasterSupportCard>,
    pub skills: HashMap<i32, MasterSkill>,
    pub factors: HashMap<i32, MasterFactor>,
    pub scenarios: HashMap<i32, MasterScenario>,
    pub latest_scenario_id: i32,
    pub relation_points: HashMap<i32, i32>,
    pub chara_relation_types: HashMap<i32, Vec<i32>>,
    pub effect_names: HashMap<i32, String>,
    pub race_names: HashMap<i32, String>,
    pub support_bonus_milestones: Vec<SupportBonusMilestone>,
    pub support_level_exp: HashMap<(i32, i32), i32>,
    pub track_pools: [TrackPoolStats; 5],
    pub evolved_base_gold_id: HashMap<i32, i32>,
    pub team_ranks: Vec<TeamRankRow>,
}

impl MasterData {
    pub fn get_scenario(&self, scenario_id: i32) -> Option<&MasterScenario> {
        self.scenarios
            .get(&scenario_id)
            .or_else(|| self.scenarios.get(&self.latest_scenario_id))
    }

    pub fn get_chara_name(&self, chara_id: i32) -> String {
        if let Some(n) = self.chara_names.get(&chara_id) {
            if !n.is_empty() {
                return n.clone();
            }
        }
        format!("Chara #{}", chara_id)
    }

    pub fn get_card_name(&self, card_id: i32) -> String {
        if let Some(c) = self.cards.get(&card_id) {
            if !c.name.is_empty() {
                return c.name.clone();
            }
        }
        format!("Card #{}", card_id)
    }

    pub fn get_skill_name(&self, skill_id: i32) -> String {
        if let Some(s) = self.skills.get(&skill_id) {
            if !s.name.is_empty() {
                return s.name.clone();
            }
        }
        format!("Skill #{}", skill_id)
    }

    pub fn resolve_team_rank(&self, rating: i32) -> String {
        if rating <= 0 {
            return "G".to_string();
        }
        for row in &self.team_ranks {
            if rating >= row.min_value && rating <= row.max_value {
                return row.label.clone();
            }
        }
        if let Some(last) = self.team_ranks.last() {
            if rating > last.max_value {
                return last.label.clone();
            }
        }
        // Fallback if master.mdb is unavailable
        if rating >= 360_000 {
            format!("UF{}", ((rating - 360_000) / 7_500).min(9))
        } else if rating >= 295_000 {
            let sub = ((rating - 295_000) / 6_500).min(9);
            if sub == 0 { "UG".to_string() } else { format!("UG{}", sub) }
        } else if rating >= 265_000 {
            let sub = ((rating - 265_000) / 5_000).min(5);
            if sub == 0 { "SS".to_string() } else { format!("SS{}", sub) }
        } else {
            "S+".to_string()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OwnedCard {
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub chara_name: String,
    pub rarity: i32,
    pub talent_level: i32,
    pub master: Option<MasterCard>,
}

#[derive(Clone, Debug, Default)]
pub struct OwnedSupportCard {
    pub support_card_id: i32,
    pub limit_break: i32,
    pub level: i32,
    pub max_level: i32,
    pub exp: i32,
    pub master: MasterSupportCard,
    pub stats: ComputedSupportStats,
    pub general_score: f64,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedFactor {
    pub factor_id: i32,
    pub group_id: i32,
    pub factor_type: i32,
    pub stars: i32,
    pub name: String,
    pub color_group: String,
}

#[derive(Clone, Debug, Default)]
pub struct GrandparentInfo {
    pub position_id: i32,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub rarity: i32,
    pub factors: Vec<ParsedFactor>,
    pub win_saddles: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct TrainedChara {
    pub trained_chara_id: i64,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub chara_name: String,
    pub speed: i32,
    pub stamina: i32,
    pub power: i32,
    pub guts: i32,
    pub wiz: i32,
    pub rank_score: i32,
    pub rank: i32,
    pub rarity: i32,
    pub talent_level: i32,
    pub scenario_id: i32,
    pub running_style: i32,
    pub fans: i32,
    pub wins: i32,
    pub proper_turf: i32,
    pub proper_dirt: i32,
    pub proper_short: i32,
    pub proper_mile: i32,
    pub proper_medium: i32,
    pub proper_long: i32,
    pub proper_front: i32,
    pub proper_pace: i32,
    pub proper_late: i32,
    pub proper_end: i32,
    pub skill_ids: Vec<i32>,
    pub skill_levels: HashMap<i32, i32>,
    pub factors: Vec<ParsedFactor>,
    pub grandparents: Vec<GrandparentInfo>,
    pub win_saddles: Vec<i32>,
    pub blue_stars_total: i32,
    pub pink_stars_total: i32,
    pub white_stars_total: i32,
    pub create_time: String,
    pub lineage_blue_stars: HashMap<String, i32>,
    pub lineage_pink_stars: HashMap<String, i32>,
}

#[derive(Clone, Debug, Default)]
pub struct FollowingFriend {
    pub viewer_id: i64,
    pub name: String,
    pub friend_state: i32,
    pub last_login_time: String,
    pub comment: String,
    pub circle_name: String,
    pub fan_count: i64,
    pub support_card_id: i32,
    pub support_limit_break: i32,
    pub support_exp: i32,
    pub support_level: i32,
    pub support_card_name: String,
    pub support_type_name: String,
    pub support_rarity_label: String,
    pub support_score: f64,
    pub parent_card_id: i32,
    pub parent_chara_id: i32,
    pub parent_name: String,
    pub parent_rank_score: i32,
    pub parent_rarity: i32,
    pub parent_skill_count: i32,
    pub parent_factors: Vec<ParsedFactor>,
    pub parent_blue_tags: Vec<String>,
    pub parent_pink_tags: Vec<String>,
    pub parent_green_tags: Vec<String>,
    pub parent_white_tags: Vec<String>,
    pub parent_blue_stars: i32,
    pub parent_pink_stars: i32,
    pub parent_white_count: i32,
    pub parent_blue_map: HashMap<String, i32>,
    pub parent_pink_map: HashMap<String, i32>,
    pub is_enriched_from_uma_moe: bool,
    pub left_card_id: i32,
    pub left_chara_id: i32,
    pub left_name: String,
    pub right_card_id: i32,
    pub right_chara_id: i32,
    pub right_name: String,
    pub lineage_win_count: i32,
    pub lineage_white_count: i32,
    pub lineage_blue_spark_ids: Vec<i32>,
    pub lineage_pink_spark_ids: Vec<i32>,
    pub lineage_blue_tags: Vec<String>,
    pub lineage_pink_tags: Vec<String>,
    pub main_win_saddles: Vec<i32>,
    pub left_win_saddles: Vec<i32>,
    pub right_win_saddles: Vec<i32>,
}

#[derive(Clone, Debug, Default)]
pub struct AccountData {
    pub is_loaded: bool,
    pub umadump_dir: String,
    pub last_dump_time: String,
    pub viewer_id: i64,
    pub owned_cards: Vec<OwnedCard>,
    pub owned_supports: Vec<OwnedSupportCard>,
    pub veterans: Vec<TrainedChara>,
    pub friend_viewer_ids: Vec<i64>,
    pub friend_last_checked_time: String,
    pub following_friends: Vec<FollowingFriend>,
    pub friend_by_id: HashMap<i64, FollowingFriend>,
    pub owned_card_by_id: HashMap<i32, OwnedCard>,
    pub owned_support_by_id: HashMap<i32, OwnedSupportCard>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppConfig {
    pub uma_moe_api_key: String,
    pub master_db_path: String,
    pub umadump_dir: String,
    pub umadump_exe_path: String,
    pub allow_aptitude_upgrade: bool,
    pub prefer_style_diversity: bool,
    pub excluded_chara_ids: Vec<i32>,
    pub pinned_slots: HashMap<String, i32>,
    pub selected_local_parent1: HashMap<String, i64>,
    pub selected_rental_parent2: HashMap<String, String>,
    #[serde(default)]
    pub style_overrides: HashMap<String, i32>,
    pub preferred_scenario_id: i32,
    pub scenario_mode: String,
    pub onboarding_completed: bool,
    pub language: String,
    pub theme: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            uma_moe_api_key: String::new(),
            master_db_path: String::new(),
            umadump_dir: String::new(),
            umadump_exe_path: String::new(),
            allow_aptitude_upgrade: true,
            prefer_style_diversity: true,
            excluded_chara_ids: Vec::new(),
            pinned_slots: HashMap::new(),
            selected_local_parent1: HashMap::new(),
            selected_rental_parent2: HashMap::new(),
            style_overrides: HashMap::new(),
            preferred_scenario_id: 5,
            scenario_mode: "auto".to_string(),
            onboarding_completed: false,
            language: "ru".to_string(),
            theme: "dark".to_string(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecommendedSkillItem {
    pub skill_id: i32,
    pub icon_id: i32,
    pub name: String,
    pub description: String,
    pub rarity: i32,
    pub color_tier: String,
    pub skill_type_label: String,
    pub effects_text: String,
    pub conditions_text: String,
    pub human_description: String,
    pub source: String,
    pub base_trigger_pts: i32,
    pub condition_pct: i32,
    pub wit_pct: i32,
    pub no_wit_check: bool,
    pub reliability_pct: i32,
    pub expected_tt_score: i32,
    pub base_sp_cost: i32,
    pub total_sp_cost: i32,
    pub hint_lv3_sp_cost: i32,
    pub tt_per_100_sp: i32,
    pub value_tier: String,
    pub compat_note: String,
    pub is_sp_trap: bool,
    pub group_id: i32,
    pub is_locked: bool,
    pub is_own_unique: bool,
    /// 0 = hint/other, 1 = support event, 2 = awakening/evolved, 3 = parent unique
    pub source_kind: u8,
}

#[derive(Clone, Debug, Default)]
pub struct DeckCardEntry {
    pub support_card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub type_name: String,
    pub rarity_label: String,
    pub level: i32,
    pub limit_break: i32,
    pub is_borrow: bool,
    pub score: f64,
    pub reason: String,
    pub key_skills: Vec<String>,
    pub key_skill_tiers: Vec<RecommendedSkillItem>,
    pub friendship_bonus: i32,
    pub training_eff: i32,
    pub mood_effect: i32,
    pub specialty_priority: i32,
    pub race_bonus: i32,
    pub skill_point_bonus: i32,
    pub hint_levels: i32,
    pub hint_freq: i32,
    pub failure_protection: i32,
    pub init_friendship: i32,
    pub init_stats_sum: i32,
    pub energy_cost_red: i32,
    pub wit_friend_recovery: i32,
    pub event_recovery: i32,
    pub speed_bonus: i32,
    pub stamina_bonus: i32,
    pub power_bonus: i32,
    pub guts_bonus: i32,
    pub wit_bonus: i32,
    pub stat_bonus_text: String,
    pub borrow_in_friends: bool,
    pub borrow_friends: Vec<String>,
    pub scenario_bonus_note: String,
}

#[derive(Clone, Debug, Default)]
pub struct SupportDeckPlan {
    pub cards: Vec<DeckCardEntry>,
    pub borrow_card: Option<DeckCardEntry>,
    pub deck_score: f64,
    pub deck_pattern: String,
    pub owned_count: i32,
    pub scenario_id: i32,
    pub scenario_name: String,
    pub scenario_short_name: String,
    pub is_previous_scenario: bool,
    pub scenario_bonus_summary: String,
    pub total_race_bonus: i32,
    pub recommended_blue_sparks: String,
    pub recommended_blue_array: [f64; 5],
}

#[derive(Clone, Debug, Default)]
pub struct ScenarioComparisonItem {
    pub scenario_id: i32,
    pub scenario_name: String,
    pub short_name: String,
    pub is_latest: bool,
    pub is_recommended: bool,
    pub expected_tt_score: f64,
    pub diff_vs_latest: f64,
    pub deck_pattern: String,
    pub borrow_name: String,
    pub projected_speed: i32,
    pub projected_stamina: i32,
    pub projected_power: i32,
    pub projected_guts: i32,
    pub projected_wit: i32,
    pub skill_budget_count: i32,
    pub key_note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UmaMoeCandidate {
    pub candidate_key: String,
    pub account_id: String,
    pub trainer_name: String,
    pub follower_num: i32,
    pub borrow_copy_count: i64,
    pub last_updated: String,
    pub main_card_id: i32,
    pub main_chara_id: i32,
    pub main_name: String,
    pub left_card_id: i32,
    pub left_chara_id: i32,
    pub left_name: String,
    pub right_card_id: i32,
    pub right_chara_id: i32,
    pub right_name: String,
    pub parent_rank: i32,
    pub win_count: i32,
    pub white_count: i32,
    pub combined_affinity: i32,
    pub affinity_symbol: String,
    pub combined_blue_stars: i32,
    pub combined_pink_stars: i32,
    pub target_pink_stars: i32,
    pub combined_score: f64,
    pub blue_tags: Vec<String>,
    pub pink_tags: Vec<String>,
    pub green_tags: Vec<String>,
    pub white_tags: Vec<String>,
    pub blue_spark_ids: Vec<i32>,
    pub pink_spark_ids: Vec<i32>,
    pub match_summary: String,
    pub is_following_friend: bool,
    pub source_label: String,
    pub main_win_saddles: Vec<i32>,
    pub left_win_saddles: Vec<i32>,
    pub right_win_saddles: Vec<i32>,
    pub api_affinity_score: i32,
}

#[derive(Clone, Debug, Default)]
pub struct IdealRentalBlueprint {
    pub needed_pink_name: String,
    pub needed_pink_stars: i32,
    pub secondary_pink_name: String,
    pub needed_blue_priority: String,
    pub recommended_parent_chars: Vec<String>,
    pub recommended_parent_chara_ids: Vec<i32>,
    pub uql_query: String,
    pub uma_moe_url: String,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct LocalParentOption {
    pub trained_chara_id: i64,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub rank_score: i32,
    pub affinity_to_trainee: i32,
    pub score: f64,
    pub blue_tags: Vec<String>,
    pub pink_tags: Vec<String>,
    pub white_tags: Vec<String>,
    pub summary: String,
}

#[derive(Clone, Debug, Default)]
pub struct ParentPairPlan {
    pub parent_1: Option<LocalParentOption>,
    pub top_local_parent_1: Vec<LocalParentOption>,
    pub ideal_parent_2: IdealRentalBlueprint,
    pub uma_moe_candidates: Vec<UmaMoeCandidate>,
    pub selected_rental_parent_2: Option<UmaMoeCandidate>,
    pub search_status: String,
    pub dist_s_prob_pct: i32,
}

#[derive(Clone, Debug, Default)]
pub struct TtScoreBreakdown {
    pub placement_pts: f64,
    pub skill_activation_pts: f64,
    pub good_positioning_pts: f64,
    pub start_and_time_pts: f64,
    pub ace_bonus_pts: f64,
    pub base_total_pts: f64,
    pub multiplied_total_pts: f64,
    pub projected_wit_proc_pct: i32,
    pub expected_skill_procs: f64,
    pub has_style_clash: bool,
    pub evolved_skill_count: i32,
    pub estimated_sp_budget: i32,
    pub support_bonus_pct_real: f64,
    pub score_range_low: f64,
    pub score_range_high: f64,
}

#[derive(Clone, Debug, Default)]
pub struct RunnerPlan {
    pub slot_key: String,
    pub category_index: usize,
    pub category_name: String,
    pub slot_index: usize,
    pub is_ace: bool,
    pub is_pinned: bool,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub chara_name: String,
    pub rarity: i32,
    pub talent_level: i32,
    pub style_id: i32,
    pub style_name: String,
    pub surface_apt: String,
    pub distance_apt: String,
    pub style_apt: String,
    pub growth_summary: String,
    pub expected_tt_score: f64,
    pub projected_rank_score: i32,
    pub unique_skill_id: i32,
    pub unique_skill_icon_id: i32,
    pub unique_skill_name: String,
    pub unique_reliability: f64,
    pub awakening_notes: Vec<String>,
    pub awakening_unlock_items: Vec<RecommendedSkillItem>,
    pub target_skills: Vec<String>,
    pub recommended_skills: Vec<RecommendedSkillItem>,
    pub all_aptitudes: HashMap<String, String>,
    pub target_stats: HashMap<String, i32>,
    pub projected_stats: HashMap<String, i32>,
    pub score_breakdown: TtScoreBreakdown,
    pub deck: SupportDeckPlan,
    pub parents: ParentPairPlan,
    pub build_notes: String,
    pub scenario_id: i32,
    pub scenario_name: String,
    pub scenario_short_name: String,
    pub is_previous_scenario: bool,
    pub scenario_diff_vs_latest: f64,
    pub scenario_reason: String,
    pub scenario_caps: HashMap<String, i32>,
    pub scenario_comparisons: Vec<ScenarioComparisonItem>,
}

#[derive(Clone, Debug, Default)]
pub struct CategoryPlan {
    pub category_index: usize,
    pub category_id: String,
    pub category_name_ru: String,
    pub category_name_en: String,
    pub runners: Vec<RunnerPlan>,
    pub category_team_bonus_pts: f64,
    pub total_category_score: f64,
    pub avg_category_score: f64,
    pub win_prob_pct: i32,
    pub recommended_scenario_id: i32,
    pub recommended_scenario_name: String,
    pub recommended_scenario_short: String,
    pub is_previous_scenario_better: bool,
    pub latest_scenario_short: String,
    pub latest_scenario_score: f64,
    pub scenario_score_diff: f64,
    pub scenario_reason: String,
    pub scenario_comparisons: Vec<ScenarioComparisonItem>,
}

#[derive(Clone, Debug, Default)]
pub struct CurrentRunnerEntry {
    pub slot_key: String,
    pub category_index: usize,
    pub category_name: String,
    pub slot_index: usize,
    pub is_ace: bool,
    pub trained_chara_id: i64,
    pub card_id: i32,
    pub chara_id: i32,
    pub name: String,
    pub rank_score: i32,
    pub speed: i32,
    pub stamina: i32,
    pub power: i32,
    pub guts: i32,
    pub wiz: i32,
    pub style_id: i32,
    pub style_name: String,
    pub surface_apt: String,
    pub distance_apt: String,
    pub style_apt: String,
    pub skill_count: i32,
    pub dead_skill_count: i32,
    pub skill_details: Vec<VeteranSkillAuditItem>,
    pub estimated_tt_score: f64,
    pub score_breakdown: TtScoreBreakdown,
    pub warnings: String,
}

#[derive(Clone, Debug, Default)]
pub struct VeteranSkillAuditItem {
    pub skill_id: i32,
    pub icon_id: i32,
    pub name: String,
    pub color_tier: String,
    pub skill_type_label: String,
    pub is_compatible: bool,
    pub is_sp_trap: bool,
    pub is_dead: bool,
    pub reliability_pct: i32,
    pub expected_tt_pts: i32,
    pub status_note: String,
    pub effects_text: String,
    pub conditions_text: String,
    pub human_description: String,
    pub description: String,
}

#[derive(Clone, Debug, Default)]
pub struct SupportLbSpike {
    pub support_card_id: i32,
    pub name: String,
    pub type_name: String,
    pub rarity_label: String,
    pub cur_lb: i32,
    pub next_lb: i32,
    pub cur_level: i32,
    pub next_level: i32,
    pub cur_score: f64,
    pub next_score: f64,
    pub jump_pct: i32,
    pub highlights: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MultiSlotRentalItem {
    pub account_id: String,
    pub trainer_name: String,
    pub is_following: bool,
    pub support_card_name: String,
    pub support_lb: i32,
    pub parent_name: String,
    pub parent_blue_tags: Vec<String>,
    pub parent_pink_tags: Vec<String>,
    pub covered_slots: Vec<String>,
    pub coverage_count: usize,
    pub score: f64,
}

#[derive(Clone, Debug, Default)]
pub struct WhatIfBuildResult {
    pub style_id: i32,
    pub style_name: String,
    pub stats: HashMap<String, i32>,
    pub delta_stats: HashMap<String, i32>,
    pub sp_budget: i32,
    pub rank_score: i32,
    pub delta_rank: i32,
    pub tt_score: f64,
    pub delta_tt: f64,
    pub wit_proc_pct: i32,
    pub expected_procs: f64,
    pub deck_cards: Vec<DeckCardEntry>,
}

#[derive(Clone, Debug, Default)]
pub struct UpgradePriorityItem {
    pub priority_rank: i32,
    pub slot_key: String,
    pub category_name: String,
    pub current_name: String,
    pub current_score: i32,
    pub planned_name: String,
    pub planned_score: f64,
    pub gain: f64,
    pub action_summary: String,
}

#[derive(Clone, Debug, Default)]
pub struct CategoryPlanLite {
    pub category_index: usize,
    pub category_id: String,
    pub category_name_ru: String,
    pub runners: Vec<CurrentRunnerEntry>,
    pub category_team_bonus_pts: f64,
    pub total_category_score: f64,
    pub avg_category_score: f64,
    pub win_prob_pct: i32,
}

#[derive(Clone, Debug, Default)]
pub struct CurrentTeamPlan {
    pub categories: Vec<CategoryPlanLite>,
    pub total_score: f64,
}

#[derive(Clone, Debug, Default)]
pub struct FriendAuditEntry {
    pub viewer_id: i64,
    pub name: String,
    pub friend_state: i32,
    pub friend_state_label: String,
    pub last_login_time: String,
    pub days_since_login: i32,
    pub support_card_id: i32,
    pub support_card_name: String,
    pub support_type: String,
    pub support_rarity: String,
    pub support_lb: i32,
    pub support_utility_score: f64,
    pub support_note: String,
    pub user_owns_same_or_better: bool,
    pub parent_name: String,
    pub parent_blue_tags: Vec<String>,
    pub parent_pink_tags: Vec<String>,
    pub parent_white_count: i32,
    pub parent_utility_score: f64,
    pub parent_note: String,
    pub is_enriched: bool,
    pub used_in_slots: Vec<String>,
    pub total_utility_score: f64,
    pub verdict: String,
    pub verdict_label_ru: String,
    pub verdict_reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct FriendAuditSummary {
    pub total_following: i32,
    pub mutual_count: i32,
    pub keep_essential: i32,
    pub keep_useful: i32,
    pub duplicate_count: i32,
    pub outdated_count: i32,
    pub enriched_count: i32,
    pub last_checked_time: String,
}

#[derive(Clone, Debug, Default)]
pub struct TeamTrialsPlan {
    pub generated_at: String,
    pub total_expected_tt_score: f64,
    pub expected_avg_tt_score: f64,
    pub current_team_tt_score: f64,
    pub current_avg_tt_score: f64,
    pub total_base_score: f64,
    pub current_base_score: f64,
    pub support_bonus_pct: f64,
    pub opponent_bonus_pct: f64,
    pub win_streak_bonus_pct: f64,
    pub team_score_multiplier: f64,
    pub planned_team_rating: i32,
    pub planned_team_rank: String,
    pub current_team_rating: i32,
    pub current_team_rank: String,
    pub current_opponent_bonus_pct: f64,
    pub current_team_multiplier: f64,
    pub categories: Vec<CategoryPlan>,
    pub current_team: CurrentTeamPlan,
    pub upgrade_priorities: Vec<UpgradePriorityItem>,
    pub friend_audit: Vec<FriendAuditEntry>,
    pub friend_audit_summary: FriendAuditSummary,
    pub support_lb_spikes: Vec<SupportLbSpike>,
    pub multi_slot_rentals: Vec<MultiSlotRentalItem>,
    pub warnings: Vec<String>,
    pub scenario_mode: String,
    pub latest_scenario_id: i32,
    pub latest_scenario_name: String,
    pub any_previous_scenario_better: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DumpStatusDto {
    pub exe_found: bool,
    pub exe_path: String,
    pub output_dir: String,
    pub is_running: bool,
    pub mode: String,
    pub exit_code: i32,
    pub last_run_time: String,
    pub logs: Vec<String>,
    pub file_timestamps: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct SupportHolderRow {
    pub account_id: String,
    pub trainer_name: String,
    pub follower_num: i32,
    pub limit_break: i32,
    pub last_updated: String,
    pub is_friend: bool,
}
