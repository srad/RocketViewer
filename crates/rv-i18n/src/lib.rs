use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use rv_domain::{AppError, DomainResult, Localizer};
use std::collections::HashMap;
use unic_langid::LanguageIdentifier;

pub const LOCALE_EN_US: &str = "en-US";
pub const LOCALE_DE_DE: &str = "de-DE";
pub const LOCALE_FR_FR: &str = "fr-FR";
pub const LOCALE_ES_ES: &str = "es-ES";

pub const ALL_LOCALES: [&str; 4] = [LOCALE_EN_US, LOCALE_DE_DE, LOCALE_FR_FR, LOCALE_ES_ES];

pub const FTL_EN_US: &str = include_str!("../locales/en-US/main.ftl");
pub const FTL_DE_DE: &str = include_str!("../locales/de-DE/main.ftl");
pub const FTL_FR_FR: &str = include_str!("../locales/fr-FR/main.ftl");
pub const FTL_ES_ES: &str = include_str!("../locales/es-ES/main.ftl");

pub struct FluentLocalizer {
    active: String,
    bundles: HashMap<String, FluentBundle<FluentResource>>,
    pseudo_mode: bool,
}

impl std::fmt::Debug for FluentLocalizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FluentLocalizer")
            .field("active", &self.active)
            .field("pseudo_mode", &self.pseudo_mode)
            .finish()
    }
}

impl FluentLocalizer {
    pub fn new(preferred_locale: Option<&str>) -> DomainResult<Self> {
        let mut bundles = HashMap::new();
        bundles.insert(
            LOCALE_EN_US.to_string(),
            build_bundle(LOCALE_EN_US, FTL_EN_US)?,
        );
        bundles.insert(
            LOCALE_DE_DE.to_string(),
            build_bundle(LOCALE_DE_DE, FTL_DE_DE)?,
        );
        bundles.insert(
            LOCALE_FR_FR.to_string(),
            build_bundle(LOCALE_FR_FR, FTL_FR_FR)?,
        );
        bundles.insert(
            LOCALE_ES_ES.to_string(),
            build_bundle(LOCALE_ES_ES, FTL_ES_ES)?,
        );

        let active = preferred_locale
            .and_then(resolve_supported_locale)
            .unwrap_or(LOCALE_EN_US)
            .to_string();

        Ok(Self {
            active,
            bundles,
            pseudo_mode: false,
        })
    }

    pub fn from_system_locale() -> DomainResult<Self> {
        let detected = sys_locale::get_locale();
        Self::new(detected.as_deref())
    }

    pub fn set_pseudo_mode(&mut self, enabled: bool) {
        self.pseudo_mode = enabled;
    }

    pub fn is_pseudo_mode(&self) -> bool {
        self.pseudo_mode
    }
}

fn build_bundle(locale_id: &str, ftl_source: &str) -> DomainResult<FluentBundle<FluentResource>> {
    let langid: LanguageIdentifier = locale_id
        .parse()
        .map_err(|e| AppError::Localization(format!("invalid langid '{locale_id}': {e}")))?;
    let resource = FluentResource::try_new(ftl_source.to_string()).map_err(|(_, errs)| {
        AppError::Localization(format!("FTL parse errors in {locale_id}: {errs:?}"))
    })?;
    let mut bundle = FluentBundle::new_concurrent(vec![langid]);
    bundle.set_use_isolating(false);
    bundle.add_resource(resource).map_err(|errs| {
        AppError::Localization(format!("FTL resource errors in {locale_id}: {errs:?}"))
    })?;
    Ok(bundle)
}

pub fn resolve_supported_locale(raw: &str) -> Option<&'static str> {
    let normalized = raw.trim().replace('_', "-").to_ascii_lowercase();
    let primary = normalized.split('-').next().unwrap_or("");
    match primary {
        "de" => Some(LOCALE_DE_DE),
        "fr" => Some(LOCALE_FR_FR),
        "es" => Some(LOCALE_ES_ES),
        "en" => Some(LOCALE_EN_US),
        _ => None,
    }
}

fn pseudo_localize(input: &str) -> String {
    let mapped: String = input
        .chars()
        .map(|c| match c {
            'a' => 'ä',
            'e' => 'ë',
            'i' => 'ï',
            'o' => 'ö',
            'u' => 'ü',
            'A' => 'Ä',
            'E' => 'Ë',
            'I' => 'Ï',
            'O' => 'Ö',
            'U' => 'Ü',
            other => other,
        })
        .collect();
    let pad_len = (input.chars().count() / 3).max(2);
    let padding: String = "~".repeat(pad_len);
    format!("[!! {mapped} {padding} !!]")
}

impl Localizer for FluentLocalizer {
    fn active_locale(&self) -> &str {
        &self.active
    }

    fn set_locale(&mut self, locale: &str) -> DomainResult<()> {
        let resolved = resolve_supported_locale(locale)
            .ok_or_else(|| AppError::Localization(format!("unsupported locale '{locale}'")))?;
        self.active = resolved.to_string();
        Ok(())
    }

    fn available_locales(&self) -> Vec<&'static str> {
        ALL_LOCALES.to_vec()
    }

    fn translate(&self, key: &str, args: &[(&str, String)]) -> String {
        let mut fluent_args = FluentArgs::new();
        for (k, v) in args {
            fluent_args.set(*k, FluentValue::from(v.as_str()));
        }

        let try_bundle = |bundle_key: &str| -> Option<String> {
            let bundle = self.bundles.get(bundle_key)?;
            let msg = bundle.get_message(key)?;
            let pattern = msg.value()?;
            let mut errors = Vec::new();
            let formatted = bundle.format_pattern(pattern, Some(&fluent_args), &mut errors);
            Some(formatted.into_owned())
        };

        let result = try_bundle(&self.active)
            .or_else(|| try_bundle(LOCALE_EN_US))
            .unwrap_or_else(|| key.to_string());

        if self.pseudo_mode {
            pseudo_localize(&result)
        } else {
            result
        }
    }

    fn format_file_size(&self, bytes: u64) -> String {
        let comma_decimal = matches!(
            self.active.as_str(),
            LOCALE_DE_DE | LOCALE_FR_FR | LOCALE_ES_ES
        );
        let units = ["B", "KB", "MB", "GB", "TB"];
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        let mut value = bytes as f64;
        let mut unit_idx = 0usize;
        while value >= 1024.0 && unit_idx < units.len() - 1 {
            value /= 1024.0;
            unit_idx += 1;
        }
        let raw = format!("{value:.2}");
        let localized = if comma_decimal {
            raw.replace('.', ",")
        } else {
            raw
        };
        format!("{localized} {}", units[unit_idx])
    }

    fn format_dimensions(&self, width: u32, height: u32) -> String {
        let sep = match self.active.as_str() {
            LOCALE_DE_DE | LOCALE_ES_ES => '.',
            LOCALE_FR_FR => ' ',
            _ => ',',
        };
        format!(
            "{} × {}",
            format_grouped_u32(width, sep),
            format_grouped_u32(height, sep)
        )
    }

    fn format_zoom_percent(&self, scale: f32) -> String {
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let pct = (safe_scale * 100.0).round() as i64;
        self.translate("footer-zoom-percent", &[("percent", pct.to_string())])
    }
}

fn format_grouped_u32(value: u32, sep: char) -> String {
    let digits = value.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn extract_ftl_keys_and_vars(ftl: &str) -> BTreeMap<String, BTreeSet<String>> {
        let mut map = BTreeMap::new();
        for line in ftl.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, val)) = trimmed.split_once('=') {
                let key = key.trim().to_string();
                let mut vars = BTreeSet::new();
                let mut rest = val;
                while let Some(idx) = rest.find('$') {
                    let after = &rest[idx + 1..];
                    let var_name: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                        .collect();
                    if !var_name.is_empty() {
                        vars.insert(var_name);
                    }
                    rest = after;
                }
                map.insert(key, vars);
            }
        }
        map
    }

    #[test]
    fn all_four_locales_have_exact_key_and_placeholder_parity() {
        let en = extract_ftl_keys_and_vars(FTL_EN_US);
        let others = [
            (LOCALE_DE_DE, extract_ftl_keys_and_vars(FTL_DE_DE)),
            (LOCALE_FR_FR, extract_ftl_keys_and_vars(FTL_FR_FR)),
            (LOCALE_ES_ES, extract_ftl_keys_and_vars(FTL_ES_ES)),
        ];
        assert!(!en.is_empty());
        for (locale, map) in &others {
            assert_eq!(
                en.keys().collect::<Vec<_>>(),
                map.keys().collect::<Vec<_>>(),
                "key mismatch between en-US and {locale}"
            );
            for (k, en_vars) in &en {
                assert_eq!(
                    en_vars,
                    map.get(k).unwrap(),
                    "placeholder mismatch for {locale}/{k}"
                );
            }
        }
    }

    #[test]
    fn all_keys_format_and_locale_switching_work() {
        let keys = extract_ftl_keys_and_vars(FTL_EN_US);
        for locale in ALL_LOCALES {
            let loc = FluentLocalizer::new(Some(locale)).unwrap();
            for (k, vars) in &keys {
                let args: Vec<(&str, String)> =
                    vars.iter().map(|v| (v.as_str(), "sample".into())).collect();
                let out = loc.translate(k, &args);
                assert!(!out.is_empty() && out != *k);
            }
        }
        let mut loc = FluentLocalizer::new(Some("ja-JP")).unwrap();
        assert_eq!(loc.active_locale(), LOCALE_EN_US);
        assert_eq!(resolve_supported_locale("default"), None);
        assert_eq!(loc.format_zoom_percent(f32::NAN), "100%");
        loc.set_locale("de_AT").unwrap();
        assert_eq!(loc.translate("action-next", &[]), "Weiter");
        loc.set_locale("fr_CA").unwrap();
        assert_eq!(loc.translate("action-next", &[]), "Suivant");
        loc.set_locale("es-MX").unwrap();
        assert_eq!(loc.translate("action-next", &[]), "Siguiente");
        loc.set_pseudo_mode(true);
        assert!(loc.translate("guard-title", &[]).starts_with("[!! "));
    }
}
