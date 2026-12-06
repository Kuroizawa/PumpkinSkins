//! Embedded 60-locale repository, custom override layering, and per-key locale fallback
//! (`MessageLoader` + `LocaleManager`, spec07 §5–§6 and Plan E2).

use std::collections::HashMap;
use std::fmt;

use crate::utils::{LocaleTag, parse_locale_strict};

use super::message::{Message, PumpkinMessage};

/// All 60 shipped SkinsRestorer locale files, embedded verbatim from `crates/skins-core/locales/`.
pub const BUNDLED_LOCALES: &[(&str, &str)] = &[
    ("locale.json", include_str!("../../locales/locale.json")),
    ("locale_af.json", include_str!("../../locales/locale_af.json")),
    ("locale_ar.json", include_str!("../../locales/locale_ar.json")),
    ("locale_ast.json", include_str!("../../locales/locale_ast.json")),
    ("locale_az.json", include_str!("../../locales/locale_az.json")),
    ("locale_ba.json", include_str!("../../locales/locale_ba.json")),
    ("locale_be.json", include_str!("../../locales/locale_be.json")),
    ("locale_bg.json", include_str!("../../locales/locale_bg.json")),
    ("locale_br.json", include_str!("../../locales/locale_br.json")),
    ("locale_bs.json", include_str!("../../locales/locale_bs.json")),
    ("locale_ca.json", include_str!("../../locales/locale_ca.json")),
    ("locale_cs.json", include_str!("../../locales/locale_cs.json")),
    ("locale_cy.json", include_str!("../../locales/locale_cy.json")),
    ("locale_da.json", include_str!("../../locales/locale_da.json")),
    ("locale_de.json", include_str!("../../locales/locale_de.json")),
    ("locale_de_AT.json", include_str!("../../locales/locale_de_AT.json")),
    ("locale_de_CH.json", include_str!("../../locales/locale_de_CH.json")),
    ("locale_el.json", include_str!("../../locales/locale_el.json")),
    ("locale_en_PT.json", include_str!("../../locales/locale_en_PT.json")),
    ("locale_eo.json", include_str!("../../locales/locale_eo.json")),
    ("locale_es.json", include_str!("../../locales/locale_es.json")),
    ("locale_es_AR.json", include_str!("../../locales/locale_es_AR.json")),
    ("locale_et.json", include_str!("../../locales/locale_et.json")),
    ("locale_fa.json", include_str!("../../locales/locale_fa.json")),
    ("locale_fi.json", include_str!("../../locales/locale_fi.json")),
    ("locale_fil.json", include_str!("../../locales/locale_fil.json")),
    ("locale_fo.json", include_str!("../../locales/locale_fo.json")),
    ("locale_fr.json", include_str!("../../locales/locale_fr.json")),
    ("locale_he.json", include_str!("../../locales/locale_he.json")),
    ("locale_hi.json", include_str!("../../locales/locale_hi.json")),
    ("locale_hr.json", include_str!("../../locales/locale_hr.json")),
    ("locale_hu.json", include_str!("../../locales/locale_hu.json")),
    ("locale_id.json", include_str!("../../locales/locale_id.json")),
    ("locale_it.json", include_str!("../../locales/locale_it.json")),
    ("locale_ja.json", include_str!("../../locales/locale_ja.json")),
    ("locale_ka.json", include_str!("../../locales/locale_ka.json")),
    ("locale_ko.json", include_str!("../../locales/locale_ko.json")),
    ("locale_lol.json", include_str!("../../locales/locale_lol.json")),
    ("locale_lt.json", include_str!("../../locales/locale_lt.json")),
    ("locale_lv.json", include_str!("../../locales/locale_lv.json")),
    ("locale_nl.json", include_str!("../../locales/locale_nl.json")),
    ("locale_no.json", include_str!("../../locales/locale_no.json")),
    ("locale_pl.json", include_str!("../../locales/locale_pl.json")),
    ("locale_pt.json", include_str!("../../locales/locale_pt.json")),
    ("locale_pt_BR.json", include_str!("../../locales/locale_pt_BR.json")),
    ("locale_ro.json", include_str!("../../locales/locale_ro.json")),
    ("locale_ru.json", include_str!("../../locales/locale_ru.json")),
    ("locale_sk.json", include_str!("../../locales/locale_sk.json")),
    ("locale_sl.json", include_str!("../../locales/locale_sl.json")),
    ("locale_sr.json", include_str!("../../locales/locale_sr.json")),
    ("locale_sr_Latn.json", include_str!("../../locales/locale_sr_Latn.json")),
    ("locale_sv.json", include_str!("../../locales/locale_sv.json")),
    ("locale_th.json", include_str!("../../locales/locale_th.json")),
    ("locale_tr.json", include_str!("../../locales/locale_tr.json")),
    ("locale_tt.json", include_str!("../../locales/locale_tt.json")),
    ("locale_uk.json", include_str!("../../locales/locale_uk.json")),
    ("locale_vi.json", include_str!("../../locales/locale_vi.json")),
    ("locale_zh_cn.json", include_str!("../../locales/locale_zh_cn.json")),
    ("locale_zh_hk.json", include_str!("../../locales/locale_zh_hk.json")),
    ("locale_zh_tw.json", include_str!("../../locales/locale_zh_tw.json")),
];

/// Error returned while loading or verifying locale JSON files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocaleError {
    InvalidLocaleFilename { file_name: String, detail: String },
    InvalidJson { file_name: String, detail: String },
    UnknownEnglishKey { key: String },
    MissingMessage { message: Message },
    MissingEnglishTranslation { message: Message },
}

impl fmt::Display for LocaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocaleFilename { file_name, detail } => {
                write!(f, "invalid locale file name '{file_name}': {detail}")
            }
            Self::InvalidJson { file_name, detail } => {
                write!(f, "invalid locale JSON in '{file_name}': {detail}")
            }
            Self::UnknownEnglishKey { key } => {
                write!(f, "no message enum found for English key '{key}'")
            }
            Self::MissingMessage { message } => {
                write!(f, "message '{}' not found in locale repository", message.key())
            }
            Self::MissingEnglishTranslation { message } => {
                write!(
                    f,
                    "message '{}' does not have a default English translation",
                    message.key()
                )
            }
        }
    }
}

impl std::error::Error for LocaleError {}

/// Diagnostics returned by [`LocaleRepository::load_custom_json`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomLoadReport {
    pub locale: Option<LocaleTag>,
    pub loaded_count: usize,
    pub unknown_keys: Vec<String>,
}

/// Derive a [`LocaleTag`] from a locale filename (`MessageLoader.getTranslationLocale`, spec07 §5.1).
///
/// - Names starting with `"locale_"` strip `"locale_"` and trailing `".json"` and run
///   [`parse_locale_strict`].
/// - Any other name (such as `"locale.json"` or `"my.json"`) resolves to English (`en`).
pub fn get_translation_locale(file_name: &str) -> Result<LocaleTag, LocaleError> {
    if let Some(after_prefix) = file_name.strip_prefix("locale_") {
        let stripped = after_prefix.strip_suffix(".json").unwrap_or(after_prefix);
        parse_locale_strict(stripped).map_err(|detail| LocaleError::InvalidLocaleFilename {
            file_name: file_name.to_string(),
            detail,
        })
    } else {
        Ok(LocaleTag::english())
    }
}

/// In-memory translation store (`LocaleManager`, spec07 §5.2–§5.3).
#[derive(Debug, Clone)]
pub struct LocaleRepository {
    messages: HashMap<Message, HashMap<LocaleTag, String>>,
    pumpkin_messages: HashMap<PumpkinMessage, HashMap<LocaleTag, String>>,
}

impl LocaleRepository {
    /// Create an empty repository (for custom/unit-test construction).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            messages: HashMap::new(),
            pumpkin_messages: HashMap::new(),
        }
    }

    /// Load all 60 bundled SkinsRestorer locale files and verify English completeness.
    pub fn load_bundled() -> Result<Self, LocaleError> {
        let mut repo = Self::empty();
        for &(file_name, content) in BUNDLED_LOCALES {
            repo.load_default_json(file_name, content)?;
        }
        for msg in PumpkinMessage::ALL {
            repo.add_pumpkin_message(msg, LocaleTag::english(), msg.default_english().to_string());
        }
        repo.verify_valid()?;
        Ok(repo)
    }

    /// Load a default (bundled) locale JSON file (spec07 §5.1 step 1).
    ///
    /// Unknown keys in English (`en`) return `Err(LocaleError::UnknownEnglishKey)`;
    /// unknown keys in non-English locales are skipped silently.
    pub fn load_default_json(&mut self, file_name: &str, json_text: &str) -> Result<usize, LocaleError> {
        let locale = get_translation_locale(file_name)?;
        let entries = parse_flat_json(file_name, json_text)?;
        let is_english = locale == LocaleTag::english();
        let mut count = 0;

        for (key, value) in entries {
            match Message::from_key(&key) {
                Some(message) => {
                    self.add_message(message, locale.clone(), value);
                    count += 1;
                }
                None if is_english => {
                    return Err(LocaleError::UnknownEnglishKey { key });
                }
                None => {}
            }
        }

        Ok(count)
    }

    /// Load a custom override locale JSON file layered on top of existing entries (spec07 §5.1 step 2).
    ///
    /// Unknown keys are skipped and recorded in [`CustomLoadReport::unknown_keys`].
    pub fn load_custom_json(
        &mut self,
        file_name: &str,
        json_text: &str,
    ) -> Result<CustomLoadReport, LocaleError> {
        let locale = get_translation_locale(file_name)?;
        let entries = parse_flat_json(file_name, json_text)?;
        let mut report = CustomLoadReport {
            locale: Some(locale.clone()),
            loaded_count: 0,
            unknown_keys: Vec::new(),
        };

        for (key, value) in entries {
            if let Some(message) = Message::from_key(&key) {
                self.add_message(message, locale.clone(), value);
                report.loaded_count += 1;
            } else if let Some(pmsg) = PumpkinMessage::from_key(&key) {
                self.add_pumpkin_message(pmsg, locale.clone(), value);
                report.loaded_count += 1;
            } else {
                report.unknown_keys.push(key);
            }
        }

        Ok(report)
    }

    /// Insert or overwrite a single translation string.
    pub fn add_message(&mut self, key: Message, locale: LocaleTag, value: String) {
        self.messages.entry(key).or_default().insert(locale, value);
    }

    /// Insert or overwrite a Pumpkin-specific translation string.
    pub fn add_pumpkin_message(&mut self, key: PumpkinMessage, locale: LocaleTag, value: String) {
        self.pumpkin_messages.entry(key).or_default().insert(locale, value);
    }

    /// Verify every [`Message`] variant exists and has a base English (`en`) translation.
    pub fn verify_valid(&self) -> Result<(), LocaleError> {
        let en = LocaleTag::english();
        for message in Message::ALL {
            let Some(locale_map) = self.messages.get(&message) else {
                return Err(LocaleError::MissingMessage { message });
            };
            if !locale_map.contains_key(&en) {
                return Err(LocaleError::MissingEnglishTranslation { message });
            }
        }
        Ok(())
    }

    /// Look up the raw MiniMessage template for `(locale, key)` using SkinsRestorer's
    /// 3-step per-key fallback (spec07 §5.3):
    /// 1. `language_REGION` (exact language + region)
    /// 2. `language` (language only)
    /// 3. `en` (English base)
    #[must_use]
    pub fn get_raw(&self, locale: &LocaleTag, key: Message) -> Option<&str> {
        let locale_map = self.messages.get(&key)?;
        let normalized = LocaleTag::new(&locale.language, locale.region.as_deref());
        if let Some(val) = locale_map.get(&normalized) {
            return Some(val.as_str());
        }
        let lang_only = normalized.language_only();
        if let Some(val) = locale_map.get(&lang_only) {
            return Some(val.as_str());
        }
        locale_map.get(&LocaleTag::english()).map(String::as_str)
    }

    /// Look up the raw MiniMessage template for a [`PumpkinMessage`] using the same 3-step fallback.
    #[must_use]
    pub fn get_pumpkin_raw(&self, locale: &LocaleTag, key: PumpkinMessage) -> Option<&str> {
        let locale_map = self.pumpkin_messages.get(&key)?;
        let normalized = LocaleTag::new(&locale.language, locale.region.as_deref());
        if let Some(val) = locale_map.get(&normalized) {
            return Some(val.as_str());
        }
        let lang_only = normalized.language_only();
        if let Some(val) = locale_map.get(&lang_only) {
            return Some(val.as_str());
        }
        locale_map.get(&LocaleTag::english()).map(String::as_str)
    }
}

fn parse_flat_json(file_name: &str, json_text: &str) -> Result<Vec<(String, String)>, LocaleError> {
    let val: serde_json::Value =
        serde_json::from_str(json_text).map_err(|e| LocaleError::InvalidJson {
            file_name: file_name.to_string(),
            detail: e.to_string(),
        })?;
    let Some(obj) = val.as_object() else {
        return Err(LocaleError::InvalidJson {
            file_name: file_name.to_string(),
            detail: "root JSON value must be an object".to_string(),
        });
    };

    let mut out = Vec::with_capacity(obj.len());
    for (k, v) in obj {
        let s = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => {
                return Err(LocaleError::InvalidJson {
                    file_name: file_name.to_string(),
                    detail: format!("value for key '{k}' is not a scalar string"),
                });
            }
        };
        out.push((k.clone(), s));
    }
    Ok(out)
}
