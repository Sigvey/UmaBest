use crate::models::*;
use crate::skill_eval::SkillEvaluation;

fn is_enemy_target(target_type: i32) -> bool {
    target_type != 0 && target_type != 1 && target_type != 11
}

pub fn get_skill_type_label(sk: &MasterSkill) -> String {
    let ic = sk.icon_id;
    let s = if (10010..=10019).contains(&ic) {
        "Пассив (Speed)"
    } else if (10020..=10029).contains(&ic) {
        "Пассив (Stamina)"
    } else if (10030..=10039).contains(&ic) {
        "Пассив (Power)"
    } else if (10040..=10049).contains(&ic) {
        "Пассив (Guts)"
    } else if (10050..=10059).contains(&ic) {
        "Пассив (Wit)"
    } else if (10000..20000).contains(&ic) {
        "Пассив"
    } else if (20010..=20019).contains(&ic) {
        "Скорость"
    } else if (20020..=20029).contains(&ic) {
        "Восстановление"
    } else if (20040..=20049).contains(&ic) {
        "Ускорение"
    } else if (20050..=20059).contains(&ic) {
        if sk.ability_type_1_1 == 10 { "Старт" } else { "Позиция / Обзор" }
    } else if (20060..=20099).contains(&ic) {
        "Перестроение"
    } else if (30000..=39999).contains(&ic) {
        "Дебафф"
    } else {
        match sk.ability_type_1_1 {
            1..=5 => "Пассив",
            8 => "Обзор",
            9 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "Дебафф"
                } else {
                    "Восстановление"
                }
            }
            10 => "Старт",
            13 => "Дебафф",
            21 | 22 | 27 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "Дебафф"
                } else {
                    "Скорость"
                }
            }
            28 => "Перестроение",
            31 => {
                if sk.float_ability_value_1_1 < 0 || is_enemy_target(sk.target_type_1_1) {
                    "Дебафф"
                } else {
                    "Ускорение"
                }
            }
            _ => "Скилл",
        }
    };
    s.to_string()
}

fn fmt_dec(val: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, val);
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        trimmed.to_string()
    } else {
        s
    }
}

fn format_single_ability(ability_type: i32, float_val: i32, target_type: i32) -> String {
    if ability_type <= 0 {
        return String::new();
    }
    let enemy = is_enemy_target(target_type);
    match ability_type {
        1..=5 => {
            let stat_name = match ability_type {
                1 => "Speed",
                2 => "Stamina",
                3 => "Power",
                4 => "Guts",
                _ => "Wit",
            };
            let delta = (float_val as f64) / 10000.0;
            if delta >= 0.0 {
                format!("{} +{}", stat_name, fmt_dec(delta, 1))
            } else {
                format!("{} {}", stat_name, fmt_dec(delta, 1))
            }
        }
        6 => "Особый темп / отрыв (Runaway)".to_string(),
        8 => format!("Обзор +{} м", fmt_dec(((float_val as f64) / 10000.0).abs(), 2)),
        9 => {
            let pct = (float_val as f64) / 100.0;
            if float_val < 0 || enemy {
                format!("Снимает {}% стамины у соперников", fmt_dec(pct.abs(), 1))
            } else {
                format!("Восстанавливает +{}% стамины", fmt_dec(pct, 1))
            }
        }
        10 => format!("Уменьшает задержку на старте (×{} к времени реакции)", fmt_dec((float_val as f64) / 10000.0, 2)),
        13 => "Накладывает панику (Rushed) на соперников".to_string(),
        21 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                format!("Снижает скорость соперников на {} м/с", fmt_dec(v.abs(), 2))
            } else {
                format!("Мгновенная скорость +{} м/с", fmt_dec(v, 2))
            }
        }
        22 | 27 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                format!("Снижает целевую скорость соперников на {} м/с", fmt_dec(v.abs(), 2))
            } else {
                format!("Скорость +{} м/с", fmt_dec(v, 2))
            }
        }
        28 => format!("Ускоряет перестроение (+{})", fmt_dec(((float_val as f64) / 10000.0).abs(), 3)),
        31 => {
            let v = (float_val as f64) / 10000.0;
            if float_val < 0 || enemy {
                format!("Снижает ускорение соперников на {} м/с²", fmt_dec(v.abs(), 2))
            } else {
                format!("Ускорение +{} м/с²", fmt_dec(v, 2))
            }
        }
        _ => format!("Эффект #{}", ability_type),
    }
}

fn format_duration(float_time: i32, suppress_zero: bool) -> String {
    if float_time < 0 {
        "постоянно на всю гонку".to_string()
    } else if float_time > 0 {
        format!("базово {} сек", fmt_dec((float_time as f64) / 10000.0, 1))
    } else if suppress_zero {
        String::new()
    } else {
        "мгновенно".to_string()
    }
}

pub fn format_effects(sk: &MasterSkill) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (at, fv, tt) in [
        (sk.ability_type_1_1, sk.float_ability_value_1_1, sk.target_type_1_1),
        (sk.ability_type_1_2, sk.float_ability_value_1_2, sk.target_type_1_2),
        (sk.ability_type_1_3, sk.float_ability_value_1_3, sk.target_type_1_3),
    ] {
        let s = format_single_ability(at, fv, tt);
        if !s.is_empty() && !parts.contains(&s) {
            parts.push(s);
        }
    }

    let mut all_blocks: Vec<String> = Vec::new();
    if !parts.is_empty() {
        let mut block = parts.join(", ");
        let is_stat_passive = (1..=5).contains(&sk.ability_type_1_1) && sk.ability_type_1_2 == 0;
        let dur = format_duration(sk.float_ability_time_1, is_stat_passive);
        if !dur.is_empty() {
            block.push_str(&format!(" ({})", dur));
        }
        all_blocks.push(block);
    }

    if sk.ability_type_2_1 > 0 {
        let p21 = format_single_ability(sk.ability_type_2_1, sk.float_ability_value_2_1, sk.target_type_2_1);
        if !p21.is_empty() {
            let same = sk.ability_type_2_1 == sk.ability_type_1_1
                && sk.float_ability_value_2_1 == sk.float_ability_value_1_1
                && sk.target_type_2_1 == sk.target_type_1_1
                && sk.float_ability_time_2 == sk.float_ability_time_1;
            if !same {
                let is_stat2 = (1..=5).contains(&sk.ability_type_2_1);
                let dur2 = format_duration(sk.float_ability_time_2, is_stat2);
                let block2 = if dur2.is_empty() { p21 } else { format!("{} ({})", p21, dur2) };
                if !all_blocks.contains(&block2) {
                    all_blocks.push(block2);
                }
            }
        }
    }

    if all_blocks.is_empty() {
        if sk.description.is_empty() {
            "Особый эффект гонки".to_string()
        } else {
            sk.description.clone()
        }
    } else {
        all_blocks.join(" · ")
    }
}

pub fn format_conditions(sk: &MasterSkill) -> String {
    let mut raw_exprs: Vec<&str> = Vec::new();
    if !sk.precondition_1.is_empty() {
        raw_exprs.push(&sk.precondition_1);
    }
    if !sk.condition_1.is_empty() {
        raw_exprs.push(&sk.condition_1);
    }
    if !sk.condition_2.is_empty() && sk.condition_2 != sk.condition_1 {
        raw_exprs.push(&sk.condition_2);
    }

    let mut branches: Vec<String> = Vec::new();
    for expr in raw_exprs {
        let mut branch_texts: Vec<String> = Vec::new();
        for or_part in expr.split('@') {
            if branch_texts.len() >= 2 {
                break;
            }
            let parsed = parse_and_clause(or_part);
            if !parsed.is_empty() && !branch_texts.contains(&parsed) {
                branch_texts.push(parsed);
            }
        }
        if !branch_texts.is_empty() {
            let joined = branch_texts.join(" ИЛИ ");
            if !branches.contains(&joined) {
                branches.push(joined);
            }
        }
    }

    if branches.is_empty() {
        "Срабатывает без жёстких ограничений".to_string()
    } else {
        branches.join(" · ")
    }
}

fn parse_and_clause(clause: &str) -> String {
    if clause.is_empty() {
        return String::new();
    }
    let mut list: Vec<String> = Vec::new();
    for tok in clause.split('&') {
        let t = tok.trim();
        if t.is_empty() {
            continue;
        }
        let txt = translate_token(t);
        if !txt.is_empty() && !list.contains(&txt) {
            list.push(txt);
        }
    }
    list.join(", ")
}

fn phase_name_ru(phase: i32) -> &'static str {
    match phase {
        0 => "ранняя фаза",
        1 => "середина гонки",
        2 => "поздняя фаза",
        3 => "финальный спурт",
        _ => "фаза",
    }
}

fn parse_suffix_int(t: &str, prefix: &str) -> Option<i32> {
    t.strip_prefix(prefix).and_then(|s| s.parse::<i32>().ok())
}

fn translate_token(t: &str) -> String {
    match t {
        "always==1" => return "активируется автоматически в начале гонки".to_string(),
        "is_lastspurt==1" => return "финальный спурт".to_string(),
        "is_finalcorner==1" => return "финальный поворот".to_string(),
        "is_finalcorner_random==1" => return "случайная точка финального поворота".to_string(),
        "is_finalcorner_laterhalf==1" => return "вторая половина финального поворота".to_string(),
        "all_corner_random==1" => return "случайный поворот".to_string(),
        "straight_random==1" => return "случайная прямая".to_string(),
        "corner!=0" | "corner>=1" => return "на повороте".to_string(),
        "corner==0" => return "на прямой".to_string(),
        "slope==1" => return "на подъёме".to_string(),
        "slope==2" => return "на спуске".to_string(),
        "is_overtake==1" => return "при обгоне".to_string(),
        "blocked_front==1" => return "рядом заблокировано / плотная борьба".to_string(),
        "temptation_count==0" => return "без паники (Rushed)".to_string(),
        "is_basis_distance==1" => return "стандартная дистанция (кратна 400 м)".to_string(),
        "is_basis_distance==0" => return "нестандартная дистанция".to_string(),
        "rotation==1" => return "правый поворот".to_string(),
        "rotation==2" => return "левый поворот".to_string(),
        _ => {}
    }

    if t.starts_with("overtake_target") {
        return "при обгоне".to_string();
    }
    if t.starts_with("change_order_onetime<0") {
        return "при обгоне соперника".to_string();
    }
    if t.starts_with("change_order_onetime>0") {
        return "при потере позиции".to_string();
    }
    if t.starts_with("blocked_side_continuetime") {
        return "рядом заблокировано / плотная борьба".to_string();
    }

    if let Some(v) = parse_suffix_int(t, "distance_type==") {
        return match v {
            1 => "Спринт",
            2 => "Миля",
            3 => "Средние",
            4 => "Длинные",
            _ => "",
        }
        .to_string();
    }
    if let Some(v) = parse_suffix_int(t, "ground_type==") {
        return match v {
            1 => "Трава (Turf)",
            2 => "Грязь (Dirt)",
            _ => "",
        }
        .to_string();
    }
    if let Some(v) = parse_suffix_int(t, "running_style==") {
        return match v {
            1 => "Стиль Front",
            2 => "Стиль Pace",
            3 => "Стиль Late",
            4 => "Стиль End",
            _ => "",
        }
        .to_string();
    }
    if let Some(p) = parse_suffix_int(t, "phase_firsthalf_random==") {
        return format!("первая половина: {}", phase_name_ru(p));
    }
    if let Some(p) = parse_suffix_int(t, "phase_laterhalf_random==") {
        return format!("вторая половина: {}", phase_name_ru(p));
    }
    if let Some(p) = parse_suffix_int(t, "phase_random==") {
        return format!("случайный момент: {}", phase_name_ru(p));
    }
    if let Some(p) = parse_suffix_int(t, "phase==") {
        return phase_name_ru(p).to_string();
    }
    if let Some(p) = parse_suffix_int(t, "phase>=") {
        return format!("с фазы: {}", phase_name_ru(p));
    }
    if let Some(v) = parse_suffix_int(t, "order==") {
        return if v == 1 { "на 1-м месте".to_string() } else { format!("на {}-м месте", v) };
    }
    if let Some(v) = parse_suffix_int(t, "order<=") {
        return format!("в топ-{}", v);
    }
    if let Some(v) = parse_suffix_int(t, "order>=") {
        return format!("не выше {}-го места", v);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate<=") {
        return format!("в верхних {}% пелотона", v);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate>=") {
        let bottom = (100 - v).max(1);
        return format!("в нижних {}% пелотона (позиция ≥{}%)", bottom, v);
    }
    if let Some(v) = parse_suffix_int(t, "order_rate>") {
        return format!("ниже топ-{}%", v);
    }
    if let Some(v) = parse_suffix_int(t, "distance_rate>=") {
        return format!("после {}% дистанции", v);
    }
    if let Some(v) = parse_suffix_int(t, "distance_rate<=") {
        return format!("до {}% дистанции", v);
    }
    if let Some(v) = parse_suffix_int(t, "remain_distance<=") {
        return format!("за ≤{} м до финиша", v);
    }
    if let Some(v) = parse_suffix_int(t, "remain_distance>=") {
        return format!("≥{} м до финиша", v);
    }
    if let Some(v) = parse_suffix_int(t, "hp_per<=") {
        return format!("при стамине ≤{}%", v);
    }
    if let Some(v) = parse_suffix_int(t, "bashin_diff_infront<=").or_else(|| parse_suffix_int(t, "bashin_diff_behind<=")) {
        return format!("соперник рядом (≤{} корп.)", v);
    }
    if let Some(v) = parse_suffix_int(t, "near_count>=") {
        return format!("рядом ≥{} соперников", v);
    }
    if let Some(v) = parse_suffix_int(t, "activate_count_all>=") {
        return format!("после активации ≥{} скиллов", v);
    }
    if let Some(v) = parse_suffix_int(t, "ground_condition==") {
        let gc = match v {
            1 => "Firm",
            2 => "Good",
            3 => "Soft",
            _ => "Heavy",
        };
        return format!("покрытие {}", gc);
    }
    if let Some(v) = parse_suffix_int(t, "weather==") {
        let w = match v {
            1 => "Солнечно",
            2 => "Облачно",
            3 => "Дождь",
            _ => "Снег",
        };
        return format!("погода {}", w);
    }
    if let Some(v) = parse_suffix_int(t, "season==") {
        let s = match v {
            1 => "Весна",
            2 => "Лето",
            3 => "Осень",
            _ => "Зима",
        };
        return format!("сезон {}", s);
    }
    String::new()
}

pub fn populate_skill_item(item: &mut RecommendedSkillItem, sk: Option<&MasterSkill>, ev: Option<&SkillEvaluation>) {
    if let Some(skill) = sk {
        item.icon_id = skill.icon_id;
        item.skill_type_label = skill.cached_skill_type_label.clone();
        item.effects_text = skill.cached_effects_text.clone();
        item.conditions_text = skill.cached_conditions_text.clone();
    } else {
        item.icon_id = 0;
        item.skill_type_label = "Скилл".to_string();
        item.effects_text = "Нет данных об эффекте".to_string();
        item.conditions_text = "Срабатывает без жёстких ограничений".to_string();
    }

    if let Some(e) = ev {
        item.base_trigger_pts = e.base_trigger_pts.round() as i32;
        item.condition_pct = (e.condition_prob * 100.0).round() as i32;
        item.wit_pct = (e.wit_prob * 100.0).round() as i32;
        item.no_wit_check = e.is_native_unique || e.is_green_passive;
    } else {
        item.base_trigger_pts = 500;
        item.condition_pct = 80;
        item.wit_pct = 90;
        item.no_wit_check = false;
    }

    let wit_note = if item.no_wit_check {
        "Без проверки Wit (100% при выполнении условия).".to_string()
    } else {
        format!("Требует проверки Wit (~{}% при текущем билде).", item.wit_pct)
    };
    item.human_description = format!("{}. Условие: {}. {}", item.effects_text, item.conditions_text, wit_note);
}
