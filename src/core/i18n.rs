//! Extensible Core-side localization (i18n) support.
//!
//! Translation resources are stored as domain-split flat JSON files under
//! `locales/<lang>/<domain>.json` and embedded into the binary via `rust-embed`.
//! Adding a new language only requires adding a new `locales/<lang>/` directory
//! with matching JSON files — no Rust code changes are required.

use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, OnceLock};

use parking_lot::RwLock;
use rust_embed::RustEmbed;

/// Default language used when no explicit user preference exists.
pub const DEFAULT_LANGUAGE: &str = "en";
/// Fallback language consulted whenever a key is absent from the active locale.
pub const FALLBACK_LANGUAGE: &str = "en";

#[derive(RustEmbed)]
#[folder = "locales/"]
struct LocaleAssets;

/// Errors returned when selecting or validating a localization language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum I18nError {
    UnsupportedLanguage {
        requested: String,
        available: Vec<String>,
    },
}

impl fmt::Display for I18nError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedLanguage {
                requested,
                available,
            } => write!(
                f,
                "Unsupported language '{}' (supported: {})",
                requested,
                available.join(", ")
            ),
        }
    }
}

impl std::error::Error for I18nError {}

/// Normalize a locale identifier (e.g. `"ko-KR"` or `"en_US"` -> `"ko"`, `"en"`).
pub fn normalize_language_code(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let primary = trimmed.split(['-', '_']).next().unwrap_or(trimmed);
    primary.to_ascii_lowercase()
}

/// Immutable catalog of all embedded language bundles indexed by language code
/// and `<domain>.<key>` identifier.
#[derive(Debug, Clone)]
pub struct I18nCatalog {
    translations: BTreeMap<String, BTreeMap<String, String>>,
}

impl I18nCatalog {
    /// Load every `<lang>/<domain>.json` resource embedded from `locales/`.
    fn load_embedded() -> Self {
        let mut translations: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

        for asset_path in LocaleAssets::iter() {
            let normalized_path = asset_path.replace('\\', "/");
            let mut parts = normalized_path.split('/');
            let (Some(raw_lang), Some(file_name), None) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Some(domain) = file_name.strip_suffix(".json") else {
                continue;
            };
            let lang = normalize_language_code(raw_lang);
            if lang.is_empty() || domain.is_empty() {
                continue;
            }
            let Some(file) = LocaleAssets::get(asset_path.as_ref()) else {
                continue;
            };
            let parsed: BTreeMap<String, String> = serde_json::from_slice(file.data.as_ref())
                .unwrap_or_else(|e| {
                    panic!("Invalid locale JSON file '{}': {e}", asset_path);
                });

            let lang_map = translations.entry(lang).or_default();
            for (local_key, text) in parsed {
                let full_key = format!("{domain}.{local_key}");
                let prev = lang_map.insert(full_key.clone(), text);
                assert!(
                    prev.is_none(),
                    "Duplicate translation key '{}' in '{}'",
                    full_key,
                    asset_path
                );
            }
        }

        Self { translations }
    }

    #[cfg(test)]
    pub(crate) fn from_entries(translations: BTreeMap<String, BTreeMap<String, String>>) -> Self {
        Self { translations }
    }

    /// Sorted list of available language codes discovered in `locales/`.
    pub fn available_languages(&self) -> Vec<String> {
        self.translations.keys().cloned().collect()
    }

    /// Return `true` when `lang` (after normalization) has a resource bundle.
    pub fn is_supported(&self, lang: &str) -> bool {
        let normalized = normalize_language_code(lang);
        !normalized.is_empty() && self.translations.contains_key(&normalized)
    }

    /// Normalize and validate `lang` against the discovered locales.
    pub fn resolve_language(&self, lang: &str) -> Result<String, I18nError> {
        let normalized = normalize_language_code(lang);
        if !normalized.is_empty() && self.translations.contains_key(&normalized) {
            Ok(normalized)
        } else {
            Err(I18nError::UnsupportedLanguage {
                requested: lang.to_string(),
                available: self.available_languages(),
            })
        }
    }

    /// Look up `key` for `lang`, falling back to [`FALLBACK_LANGUAGE`] (`en`),
    /// then to returning `key` itself if missing everywhere. Never panics.
    pub fn translate(&self, lang: &str, key: &str) -> String {
        let normalized = normalize_language_code(lang);
        if let Some(map) = self.translations.get(&normalized) {
            if let Some(value) = map.get(key) {
                return value.clone();
            }
        }
        if normalized != FALLBACK_LANGUAGE {
            if let Some(fallback_map) = self.translations.get(FALLBACK_LANGUAGE) {
                if let Some(value) = fallback_map.get(key) {
                    return value.clone();
                }
            }
        }
        key.to_string()
    }

    /// Look up `key` for `lang` and substitute `{name}` placeholders.
    pub fn translate_with(&self, lang: &str, key: &str, params: &[(&str, &str)]) -> String {
        let mut rendered = self.translate(lang, key);
        for (name, value) in params {
            let needle = format!("{{{name}}}");
            rendered = rendered.replace(&needle, value);
        }
        rendered
    }

    /// Build a complete key-value bundle for `lang` with [`FALLBACK_LANGUAGE`]
    /// entries underneath so partial locales never leave missing keys in a UI.
    pub fn bundle(&self, lang: &str) -> BTreeMap<String, String> {
        let normalized = normalize_language_code(lang);
        let mut merged = self
            .translations
            .get(FALLBACK_LANGUAGE)
            .cloned()
            .unwrap_or_default();
        if normalized != FALLBACK_LANGUAGE {
            if let Some(target_map) = self.translations.get(&normalized) {
                for (k, v) in target_map {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        merged
    }

    #[cfg(test)]
    fn keys_for(&self, lang: &str) -> Option<BTreeSet<String>> {
        self.translations
            .get(&normalize_language_code(lang))
            .map(|m| m.keys().cloned().collect())
    }
}

/// Process-wide singleton catalog parsed once from the embedded `locales/` tree.
pub fn global_catalog() -> &'static I18nCatalog {
    static CATALOG: OnceLock<I18nCatalog> = OnceLock::new();
    CATALOG.get_or_init(I18nCatalog::load_embedded)
}

/// Runtime localization handle tracking the active display language independently
/// of persistent YAML storage so UI adapters can switch languages without
/// restarting Core.
#[derive(Debug, Clone)]
pub struct Localizer {
    catalog: Arc<I18nCatalog>,
    active_language: Arc<RwLock<String>>,
}

impl Default for Localizer {
    fn default() -> Self {
        Self::with_fallback(DEFAULT_LANGUAGE)
    }
}

impl Localizer {
    /// Construct a `Localizer` validated against the embedded catalog.
    pub fn new(initial_language: &str) -> Result<Self, I18nError> {
        let catalog = Arc::new(global_catalog().clone());
        Self::with_catalog(catalog, initial_language)
    }

    /// Construct a `Localizer` using `preferred_language` if supported, falling
    /// back cleanly to [`FALLBACK_LANGUAGE`] otherwise.
    pub fn with_fallback(preferred_language: &str) -> Self {
        let catalog = global_catalog();
        let resolved = catalog
            .resolve_language(preferred_language)
            .unwrap_or_else(|_| FALLBACK_LANGUAGE.to_string());
        Self {
            catalog: Arc::new(catalog.clone()),
            active_language: Arc::new(RwLock::new(resolved)),
        }
    }

    pub(crate) fn with_catalog(
        catalog: Arc<I18nCatalog>,
        initial_language: &str,
    ) -> Result<Self, I18nError> {
        let resolved = catalog.resolve_language(initial_language)?;
        Ok(Self {
            catalog,
            active_language: Arc::new(RwLock::new(resolved)),
        })
    }

    /// Return the currently active normalized language code (e.g. `"en"`, `"ko"`).
    pub fn language(&self) -> String {
        self.active_language.read().clone()
    }

    /// Switch the active language at runtime without restarting Core.
    pub fn set_language(&self, lang: &str) -> Result<String, I18nError> {
        let resolved = self.catalog.resolve_language(lang)?;
        *self.active_language.write() = resolved.clone();
        Ok(resolved)
    }

    /// List all supported language codes available in the catalog.
    pub fn available_languages(&self) -> Vec<String> {
        self.catalog.available_languages()
    }

    /// Translate `key` in the active language (with fallback to `"en"`, then `key`).
    pub fn t(&self, key: &str) -> String {
        let lang = self.language();
        self.catalog.translate(&lang, key)
    }

    /// Translate `key` in the active language and substitute `{name}` placeholders.
    pub fn t_with(&self, key: &str, params: &[(&str, &str)]) -> String {
        let lang = self.language();
        self.catalog.translate_with(&lang, key, params)
    }

    /// Export a flat merged dictionary for the requested language (or active
    /// language when `None`), suitable for a future Tauri frontend command.
    pub fn bundle(&self, lang: Option<&str>) -> BTreeMap<String, String> {
        match lang {
            Some(code) => self.catalog.bundle(code),
            None => {
                let current = self.language();
                self.catalog.bundle(&current)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        global_catalog, normalize_language_code, I18nCatalog, I18nError, Localizer,
        FALLBACK_LANGUAGE,
    };
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    fn extract_placeholders(template: &str) -> BTreeSet<String> {
        let mut placeholders = BTreeSet::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('}') {
                let name = &after[..end];
                if !name.is_empty()
                    && !name.contains('{')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    placeholders.insert(name.to_string());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        placeholders
    }

    #[test]
    fn loads_english_and_korean_resources() {
        let catalog = global_catalog();
        assert_eq!(catalog.available_languages(), vec!["en", "ko"]);
        assert_eq!(catalog.translate("en", "settings.title"), "Settings");
        assert_eq!(catalog.translate("ko", "settings.title"), "설정");
        assert_eq!(
            catalog.translate_with(
                "ko",
                "connection.status.connected",
                &[("transport", "WebTransport")]
            ),
            "WebTransport로 연결됨"
        );
    }

    #[test]
    fn language_normalization_and_support_check() {
        assert_eq!(normalize_language_code("en"), "en");
        assert_eq!(normalize_language_code("EN-US"), "en");
        assert_eq!(normalize_language_code("ko_KR"), "ko");
        assert_eq!(normalize_language_code("  "), "");

        let catalog = global_catalog();
        assert!(catalog.is_supported("en-US"));
        assert!(catalog.is_supported("ko_KR"));
        assert!(!catalog.is_supported("fr"));
        assert!(matches!(
            catalog.resolve_language("zz"),
            Err(I18nError::UnsupportedLanguage { .. })
        ));
    }

    #[test]
    fn fallback_to_english_when_language_or_key_missing() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "en".to_string(),
            BTreeMap::from([
                ("common.ok".to_string(), "OK".to_string()),
                ("settings.title".to_string(), "Settings".to_string()),
            ]),
        );
        entries.insert(
            "fr".to_string(),
            BTreeMap::from([("common.ok".to_string(), "D'accord".to_string())]),
        );
        let catalog = I18nCatalog::from_entries(entries);

        // Existing French key uses French.
        assert_eq!(catalog.translate("fr", "common.ok"), "D'accord");
        // Missing key in French falls back to English.
        assert_eq!(catalog.translate("fr", "settings.title"), "Settings");
        // Completely unsupported language falls back to English.
        assert_eq!(catalog.translate("de", "common.ok"), "OK");

        // `with_fallback` selects fallback language cleanly.
        let localizer = Localizer::with_fallback("de");
        assert_eq!(localizer.language(), FALLBACK_LANGUAGE);
    }

    #[test]
    fn missing_key_returns_key_without_panicking() {
        let catalog = global_catalog();
        assert_eq!(
            catalog.translate("ko", "nonexistent.domain.key"),
            "nonexistent.domain.key"
        );
        assert_eq!(
            catalog.translate_with("en", "missing.{x}", &[("x", "val")]),
            "missing.val"
        );
    }

    #[test]
    fn english_and_korean_have_identical_keys_and_placeholders() {
        let catalog = global_catalog();
        let en_keys = catalog.keys_for("en").expect("en locale must exist");
        let ko_keys = catalog.keys_for("ko").expect("ko locale must exist");

        let only_in_en: Vec<_> = en_keys.difference(&ko_keys).collect();
        let only_in_ko: Vec<_> = ko_keys.difference(&en_keys).collect();
        assert!(
            only_in_en.is_empty() && only_in_ko.is_empty(),
            "Locale key mismatch! only in en: {:?}, only in ko: {:?}",
            only_in_en,
            only_in_ko
        );

        for key in &en_keys {
            let en_val = catalog.translate("en", key);
            let ko_val = catalog.translate("ko", key);
            assert!(
                !en_val.trim().is_empty() && !ko_val.trim().is_empty(),
                "Empty translation for key '{key}'"
            );
            assert_eq!(
                extract_placeholders(&en_val),
                extract_placeholders(&ko_val),
                "Placeholder mismatch for key '{key}' (en='{en_val}', ko='{ko_val}')"
            );
        }
    }

    #[test]
    fn runtime_language_switching_updates_lookups_immediately() {
        let localizer = Localizer::new("en").unwrap();
        assert_eq!(localizer.t("settings.title"), "Settings");

        let new_lang = localizer.set_language("ko-KR").unwrap();
        assert_eq!(new_lang, "ko");
        assert_eq!(localizer.language(), "ko");
        assert_eq!(localizer.t("settings.title"), "설정");

        assert!(localizer.set_language("invalid").is_err());
        assert_eq!(
            localizer.language(),
            "ko",
            "failed language switch must preserve previous language"
        );
    }

    #[test]
    fn bundle_merges_fallback_under_requested_locale() {
        let mut entries = BTreeMap::new();
        entries.insert(
            "en".to_string(),
            BTreeMap::from([
                ("a".to_string(), "en-a".to_string()),
                ("b".to_string(), "en-b".to_string()),
            ]),
        );
        entries.insert(
            "ko".to_string(),
            BTreeMap::from([("a".to_string(), "ko-a".to_string())]),
        );
        let catalog = Arc::new(I18nCatalog::from_entries(entries));
        let localizer = Localizer::with_catalog(catalog, "ko").unwrap();

        let bundle = localizer.bundle(None);
        assert_eq!(bundle.get("a").map(String::as_str), Some("ko-a"));
        assert_eq!(bundle.get("b").map(String::as_str), Some("en-b"));
    }
}
