use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug, Deserialize, Default)]
pub struct LocaleMeta {
    pub code: String,
    pub name: String,
    pub short: String,
}

#[derive(Clone, Debug, Deserialize)]
struct LocaleFile {
    #[serde(rename = "_meta")]
    meta: LocaleMeta,
    strings: HashMap<String, String>,
}

#[derive(Clone, Debug)]
struct LocaleEntry {
    meta: LocaleMeta,
    strings: HashMap<String, String>,
}

struct I18nRegistry {
    locales: Vec<LocaleEntry>,
    active_idx: usize,
    fallback_idx: usize,
}

const BUILTIN_LOCALES: &[(&str, &str)] = &[
    ("ru", include_str!("../locales/ru.json")),
    ("en", include_str!("../locales/en.json")),
];

static REGISTRY: OnceLock<RwLock<I18nRegistry>> = OnceLock::new();

fn build_base_registry() -> I18nRegistry {
    let mut locales: Vec<LocaleEntry> = Vec::new();
    for (default_code, raw_json) in BUILTIN_LOCALES {
        if let Ok(parsed) = serde_json::from_str::<LocaleFile>(raw_json) {
            let mut meta = parsed.meta;
            if meta.code.trim().is_empty() {
                meta.code = (*default_code).to_string();
            }
            if meta.name.trim().is_empty() {
                meta.name = meta.code.clone();
            }
            if meta.short.trim().is_empty() {
                meta.short = meta.code.to_uppercase();
            }
            locales.push(LocaleEntry {
                meta,
                strings: parsed.strings,
            });
        }
    }

    let fallback_idx = locales
        .iter()
        .position(|l| l.meta.code.eq_ignore_ascii_case("en"))
        .unwrap_or(0);

    I18nRegistry {
        locales,
        active_idx: 0,
        fallback_idx,
    }
}

fn load_external_locales(reg: &mut I18nRegistry, dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = rd
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .collect();
    paths.sort();

    for path in paths {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let raw_clean = raw.trim_start_matches('\u{feff}');
        let Ok(parsed) = serde_json::from_str::<LocaleFile>(raw_clean) else {
            continue;
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut meta = parsed.meta;
        if meta.code.trim().is_empty() {
            meta.code = stem;
        }
        if meta.code.trim().is_empty() {
            continue;
        }
        if meta.name.trim().is_empty() {
            meta.name = meta.code.clone();
        }
        if meta.short.trim().is_empty() {
            meta.short = meta.code.chars().take(3).collect::<String>().to_uppercase();
        }

        if let Some(existing) = reg.locales.iter_mut().find(|l| l.meta.code.eq_ignore_ascii_case(&meta.code)) {
            if !meta.name.is_empty() {
                existing.meta.name = meta.name;
            }
            if !meta.short.is_empty() {
                existing.meta.short = meta.short;
            }
            for (k, v) in parsed.strings {
                if !v.is_empty() {
                    existing.strings.insert(k, v);
                }
            }
        } else {
            reg.locales.push(LocaleEntry {
                meta,
                strings: parsed.strings,
            });
        }
    }
}

fn find_locale_idx(reg: &I18nRegistry, code: &str) -> Option<usize> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    reg.locales.iter().position(|l| l.meta.code.eq_ignore_ascii_case(trimmed))
}

fn with_reg() -> &'static RwLock<I18nRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(build_base_registry()))
}

pub fn init(app_dir: &Path, data_root: &Path, preferred_code: &str) {
    let mut reg = build_base_registry();
    load_external_locales(&mut reg, &app_dir.join("locales"));
    let data_locales = data_root.join("locales");
    if data_locales != app_dir.join("locales") {
        load_external_locales(&mut reg, &data_locales);
    }
    reg.fallback_idx = find_locale_idx(&reg, "en").unwrap_or(0);
    reg.active_idx = find_locale_idx(&reg, preferred_code)
        .or_else(|| find_locale_idx(&reg, "ru"))
        .unwrap_or(0);

    let lock = with_reg();
    if let Ok(mut guard) = lock.write() {
        *guard = reg;
    }
}

pub fn set_locale(code: &str) -> bool {
    let lock = with_reg();
    if let Ok(mut guard) = lock.write() {
        if let Some(idx) = find_locale_idx(&guard, code) {
            guard.active_idx = idx;
            return true;
        }
    }
    false
}

pub fn current_meta() -> LocaleMeta {
    let lock = with_reg();
    if let Ok(guard) = lock.read() {
        if let Some(entry) = guard.locales.get(guard.active_idx) {
            return entry.meta.clone();
        }
    }
    LocaleMeta {
        code: "ru".to_string(),
        name: "Русский".to_string(),
        short: "RU".to_string(),
    }
}

pub fn available_locales() -> Vec<LocaleMeta> {
    let lock = with_reg();
    if let Ok(guard) = lock.read() {
        return guard.locales.iter().map(|l| l.meta.clone()).collect();
    }
    Vec::new()
}

pub fn t(key: &str) -> String {
    let lock = with_reg();
    if let Ok(guard) = lock.read() {
        if let Some(active) = guard.locales.get(guard.active_idx) {
            if let Some(val) = active.strings.get(key) {
                return val.clone();
            }
        }
        if let Some(fallback) = guard.locales.get(guard.fallback_idx) {
            if let Some(val) = fallback.strings.get(key) {
                return val.clone();
            }
        }
    }
    key.to_string()
}

pub fn tf(key: &str, args: &[&str]) -> String {
    let mut out = t(key);
    for (idx, arg) in args.iter().enumerate() {
        let placeholder = format!("{{{}}}", idx);
        out = out.replace(&placeholder, arg);
    }
    out
}

pub fn category_name(cat_idx: usize) -> String {
    match cat_idx {
        0 => t("cat.sprint"),
        1 => t("cat.mile"),
        2 => t("cat.medium"),
        3 => t("cat.long"),
        _ => t("cat.dirt"),
    }
}

pub fn verify_builtin_parity() -> Result<usize, Vec<String>> {
    let mut parsed_sets: Vec<(&str, BTreeSet<String>, HashMap<String, String>)> = Vec::new();
    for (code, raw_json) in BUILTIN_LOCALES {
        let f: LocaleFile = serde_json::from_str(raw_json)
            .map_err(|e| vec![format!("Failed to parse built-in locale '{}': {}", code, e)])?;
        let keys: BTreeSet<String> = f.strings.keys().cloned().collect();
        parsed_sets.push((code, keys, f.strings));
    }
    if parsed_sets.len() < 2 {
        return Err(vec!["Expected at least 2 built-in locales".to_string()]);
    }
    let mut errs = Vec::new();
    let base_code = parsed_sets[0].0;
    let base_keys = &parsed_sets[0].1;
    for (code, keys, map) in &parsed_sets {
        for (k, v) in map {
            if v.trim().is_empty() {
                errs.push(format!("{}: empty value for key '{}'", code, k));
            }
        }
        for k in base_keys.difference(keys) {
            errs.push(format!("{}: missing key '{}' (present in {})", code, k, base_code));
        }
        for k in keys.difference(base_keys) {
            errs.push(format!("{}: extra key '{}' (missing in {})", code, k, base_code));
        }
    }
    if errs.is_empty() {
        Ok(base_keys.len())
    } else {
        Err(errs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_locales_have_exact_key_parity() {
        match verify_builtin_parity() {
            Ok(count) => assert!(count > 0),
            Err(errs) => panic!("Locale parity mismatch:\n{}", errs.join("\n")),
        }
    }
}
