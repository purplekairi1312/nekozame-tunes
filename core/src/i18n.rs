//! nekozame-tunes in English, Spanish and Catalan. Each language is a file in core/i18n
//! (en.toml, es.toml, ca.toml): the English text is the key (as gettext does), the value
//! its words in that language. Words with something in them name it: "{name}". The same
//! files serve the phone app. A text a language lacks is shown in English.

use std::collections::HashMap;
use std::sync::OnceLock;

const ES: &str = include_str!("../i18n/es.toml");
const CA: &str = include_str!("../i18n/ca.toml");

pub const LANGUAGES: [&str; 3] = ["en", "es", "ca"];

static TABLE: OnceLock<HashMap<String, &'static str>> = OnceLock::new();

fn parse(text: &'static str) -> HashMap<String, &'static str> {
    let t: toml::Table = text.parse().unwrap_or_default();
    t.into_iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k, &*Box::leak(s.to_string().into_boxed_str()))))
        .collect()
}

/// the language from now on ("es", "ca"; anything else: English). Once, at the start
pub fn set(lang: &str) {
    let table = match lang {
        "es" => parse(ES),
        "ca" => parse(CA),
        _ => HashMap::new(),
    };
    let _ = TABLE.set(table);
}

/// the language from a locale's name ("ca_ES.UTF-8", "es-419", "en_GB"), if it's one of ours
pub fn from_locale(locale: &str) -> Option<&'static str> {
    let code: String = locale.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    LANGUAGES.into_iter().find(|l| *l == code)
}

/// a text in the language
pub fn get(english: &'static str) -> &'static str {
    TABLE.get().and_then(|t| t.get(english).copied()).unwrap_or(english)
}

/// a text with its {names} filled in
pub fn fill(text: &str, values: &[(&str, String)]) -> String {
    let mut out = text.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// tr!("liked"), tr!("{n} added to {name}", n = n, name = p.name)
#[macro_export]
macro_rules! tr {
    ($k:literal) => {
        $crate::i18n::get($k)
    };
    ($k:literal, $($n:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::get($k), &[$((stringify!($n), ($v).to_string())),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &'static str) -> std::collections::BTreeSet<String> {
        parse(text).into_keys().collect()
    }

    /// every language has every text, and nothing else
    #[test]
    fn complete() {
        let en = keys(include_str!("../i18n/en.toml"));
        for (name, text) in [("es", ES), ("ca", CA)] {
            let other = keys(text);
            let missing: Vec<_> = en.difference(&other).collect();
            let extra: Vec<_> = other.difference(&en).collect();
            assert!(missing.is_empty() && extra.is_empty(), "{name}: missing {missing:?}, extra {extra:?}");
        }
        // the {names} kept
        let es = parse(ES);
        let ca = parse(CA);
        for k in &en {
            let names = |s: &str| s.match_indices('{').map(|(i, _)| s[i..].split('}').next().unwrap_or("").to_string()).collect::<std::collections::BTreeSet<_>>();
            assert_eq!(names(k), names(es[k.as_str()]), "es: {k}");
            assert_eq!(names(k), names(ca[k.as_str()]), "ca: {k}");
        }
    }

    #[test]
    fn locales() {
        assert_eq!(from_locale("ca_ES.UTF-8"), Some("ca"));
        assert_eq!(from_locale("es-419"), Some("es"));
        assert_eq!(from_locale("fr_FR"), None);
        assert_eq!(fill("{n} added to {name}", &[("n", "2".into()), ("name", "Night".into())]), "2 added to Night");
    }
}
