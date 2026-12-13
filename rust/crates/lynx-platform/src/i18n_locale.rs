//! Port of `src/ui/I18nLocale.h`: maps an OS locale name to one of LYNX's interface languages.

/// "pt-BR", "pt_BR.UTF-8", "zh-Hans-CN", "zh_TW", "de-AT", "ja_JP.UTF-8@euro"... -> "pt-BR", "zh-Hans", "zh-Hant", "de",
/// "ja"; empty when the language is not in `available` (ids such as "en", "pt-BR", "zh-Hans").
pub fn language_for_locale(locale_name: &str, available: &[String]) -> String {
    let mut parts: Vec<String> = vec![String::new()];
    for c in locale_name.chars() {
        if c == '.' || c == '@' || c == ':' {
            break;
        }
        if c == '-' || c == '_' {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c.to_ascii_lowercase());
        }
    }
    let has = |id: &str| available.iter().any(|a| a == id);
    let pick = |id: &str| if has(id) { id.to_owned() } else { String::new() };
    let lang = parts[0].as_str();
    if lang.is_empty() {
        return String::new();
    }
    if lang == "zh" {
        for part in &parts[1..] {
            if part == "hant" || part == "tw" || part == "hk" || part == "mo" {
                return pick("zh-Hant");
            }
            if part == "hans" || part == "cn" || part == "sg" {
                return pick("zh-Hans");
            }
        }
        return pick("zh-Hans");
    }
    if lang == "pt" {
        return pick("pt-BR"); // the only Portuguese table: closer than English for pt-PT too
    }
    if lang == "in" {
        return pick("id"); // the old ISO code for Indonesian (Java/Android)
    }
    for a in available {
        if a.to_ascii_lowercase() == lang {
            return a.clone();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/tests.cpp: translations_os_locale_picks_the_interface_language
    #[test]
    fn os_locale_picks_the_interface_language() {
        let ids: Vec<String> = ["en", "pt-BR", "de", "es", "ja", "zh-Hans", "zh-Hant", "id", "ko"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let f = |name: &str| language_for_locale(name, &ids);
        assert_eq!(f("de-AT"), "de");
        assert_eq!(f("de_DE.UTF-8"), "de");
        assert_eq!(f("pt-BR"), "pt-BR");
        assert_eq!(f("pt_PT"), "pt-BR");
        assert_eq!(f("zh-Hans-CN"), "zh-Hans");
        assert_eq!(f("zh-CN"), "zh-Hans");
        assert_eq!(f("zh_TW.UTF-8"), "zh-Hant");
        assert_eq!(f("zh-Hant-HK"), "zh-Hant");
        assert_eq!(f("zh-HK"), "zh-Hant");
        assert_eq!(f("ja_JP.UTF-8@euro"), "ja");
        assert_eq!(f("in_ID"), "id");
        assert_eq!(f("es-419"), "es");
        assert_eq!(f("en-US"), "en");
        assert_eq!(f("ko:en"), "ko");
        assert_eq!(f("fr-FR"), "");
        assert_eq!(f("C"), "");
        assert_eq!(f(""), "");
    }
}
