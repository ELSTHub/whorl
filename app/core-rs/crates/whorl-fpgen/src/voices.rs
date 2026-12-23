//! 语音合成指纹（Go `voices.go`）：`Voice` 与 `VoicesFor`。

use serde::{Deserialize, Serialize};

/// 一个 speechSynthesis 语音条目（对应浏览器里的 SpeechSynthesisVoice）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Voice {
    #[serde(default, rename = "name")]
    pub name: String,
    #[serde(default, rename = "lang")]
    pub lang: String,
    #[serde(default, rename = "voiceURI")]
    pub voice_uri: String,
    #[serde(default, rename = "localService")]
    pub local: bool,
    #[serde(default, rename = "default")]
    pub default: bool,
}

fn windows_voice_name(locale: &str) -> Option<&'static str> {
    Some(match locale {
        "en-US" => "Microsoft David",
        "en-GB" => "Microsoft Hazel",
        "zh-CN" => "Microsoft Huihui",
        "zh-TW" => "Microsoft Yating",
        "ja-JP" => "Microsoft Haruka",
        "de-DE" => "Microsoft Hedda",
        "fr-FR" => "Microsoft Hortense",
        "es-ES" => "Microsoft Helena",
        "ru-RU" => "Microsoft Irina",
        "ko-KR" => "Microsoft Heami",
        "pt-BR" => "Microsoft Maria",
        "it-IT" => "Microsoft Elsa",
        "nl-NL" => "Microsoft Frank",
        "pl-PL" => "Microsoft Paulina",
        "tr-TR" => "Microsoft Tolga",
        "ar-SA" => "Microsoft Naayf",
        "th-TH" => "Microsoft Pattara",
        "vi-VN" => "Microsoft An",
        "id-ID" => "Microsoft Andika",
        "hi-IN" => "Microsoft Hemant",
        "pt-PT" => "Microsoft Helia",
        "sv-SE" => "Microsoft Hedvig",
        "da-DK" => "Microsoft Helle",
        "nb-NO" => "Microsoft Hedda",
        "fi-FI" => "Microsoft Heidi",
        "cs-CZ" => "Microsoft Vlasta",
        "el-GR" => "Microsoft Stefanos",
        "he-IL" => "Microsoft Asaf",
        "hu-HU" => "Microsoft Szabolcs",
        "ro-RO" => "Microsoft Andrei",
        "uk-UA" => "Microsoft Ostap",
        "sk-SK" => "Microsoft Filip",
        "bg-BG" => "Microsoft Ivan",
        "hr-HR" => "Microsoft Matej",
        "de-AT" => "Microsoft Michael",
        "de-CH" => "Microsoft Karsten",
        "fr-BE" => "Microsoft Arnaud",
        "fr-CA" => "Microsoft Claude",
        "fr-CH" => "Microsoft Lea",
        "it-CH" => "Microsoft Isabella",
        "nl-BE" => "Microsoft Bart",
        "en-AU" => "Microsoft Catherine",
        "en-CA" => "Microsoft Liam",
        "en-IE" => "Microsoft Emily",
        "en-IN" => "Microsoft Ravi",
        "en-NZ" => "Microsoft Molly",
        "en-SG" => "Microsoft Chloe",
        "en-ZA" => "Microsoft Luke",
        "en-PH" => "Microsoft Paolo",
        "en-NG" => "Microsoft Ezinne",
        "en-KE" => "Microsoft Nyambura",
        "en-PK" => "Microsoft Uzma",
        "en-AE" => "Microsoft Fatima",
        "es-MX" => "Microsoft Sabina",
        "es-US" => "Microsoft Paula",
        "es-CO" => "Microsoft Camila",
        "es-PE" => "Microsoft Elena",
        "ar-AE" => "Microsoft Hala",
        "ar-EG" => "Microsoft Salma",
        "bn-BD" => "Microsoft Tania",
        "ms-MY" => "Microsoft Yasmin",
        "ne-NP" => "Microsoft Sagar",
        "sw-KE" => "Microsoft Rehema",
        "ur-PK" => "Microsoft Waqar",
        "af-ZA" => "Microsoft Adele",
        "zh-HK" => "Microsoft Tracy",
        "fil-PH" => "Microsoft Angelo",
        _ => return None,
    })
}

fn windows_voice_lang_extra(locale: &str) -> Option<&'static str> {
    Some(match locale {
        "pt-PT" => "Portuguese (Portugal)",
        "sv-SE" => "Swedish (Sweden)",
        "da-DK" => "Danish (Denmark)",
        "nb-NO" => "Norwegian, Bokmål (Norway)",
        "fi-FI" => "Finnish (Finland)",
        "cs-CZ" => "Czech (Czechia)",
        "el-GR" => "Greek (Greece)",
        "he-IL" => "Hebrew (Israel)",
        "hu-HU" => "Hungarian (Hungary)",
        "ro-RO" => "Romanian (Romania)",
        "uk-UA" => "Ukrainian (Ukraine)",
        "sk-SK" => "Slovak (Slovakia)",
        "bg-BG" => "Bulgarian (Bulgaria)",
        "hr-HR" => "Croatian (Croatia)",
        "de-AT" => "German (Austria)",
        "de-CH" => "German (Switzerland)",
        "fr-BE" => "French (Belgium)",
        "fr-CA" => "French (Canada)",
        "fr-CH" => "French (Switzerland)",
        "it-CH" => "Italian (Switzerland)",
        "nl-BE" => "Dutch (Belgium)",
        "en-AU" => "English (Australia)",
        "en-CA" => "English (Canada)",
        "en-IE" => "English (Ireland)",
        "en-IN" => "English (India)",
        "en-NZ" => "English (New Zealand)",
        "en-SG" => "English (Singapore)",
        "en-ZA" => "English (South Africa)",
        "en-PH" => "English (Philippines)",
        "en-NG" => "English (Nigeria)",
        "en-KE" => "English (Kenya)",
        "en-PK" => "English (Pakistan)",
        "en-AE" => "English (United Arab Emirates)",
        "es-MX" => "Spanish (Mexico)",
        "es-US" => "Spanish (United States)",
        "es-CO" => "Spanish (Colombia)",
        "es-PE" => "Spanish (Peru)",
        "ar-AE" => "Arabic (United Arab Emirates)",
        "ar-EG" => "Arabic (Egypt)",
        "bn-BD" => "Bangla (Bangladesh)",
        "ms-MY" => "Malay (Malaysia)",
        "ne-NP" => "Nepali (Nepal)",
        "sw-KE" => "Kiswahili (Kenya)",
        "ur-PK" => "Urdu (Pakistan)",
        "af-ZA" => "Afrikaans (South Africa)",
        "zh-HK" => "Chinese (Traditional, Hong Kong SAR)",
        "fil-PH" => "Filipino (Philippines)",
        _ => return None,
    })
}

fn windows_voice_lang(locale: &str) -> Option<&'static str> {
    Some(match locale {
        "en-US" => "English (United States)",
        "en-GB" => "English (United Kingdom)",
        "zh-CN" => "Chinese (Simplified, PRC)",
        "zh-TW" => "Chinese (Traditional, Taiwan)",
        "ja-JP" => "Japanese (Japan)",
        "de-DE" => "German (Germany)",
        "fr-FR" => "French (France)",
        "es-ES" => "Spanish (Spain)",
        "ru-RU" => "Russian (Russia)",
        "ko-KR" => "Korean (Korea)",
        "pt-BR" => "Portuguese (Brazil)",
        "it-IT" => "Italian (Italy)",
        "nl-NL" => "Dutch (Netherlands)",
        "pl-PL" => "Polish (Poland)",
        "tr-TR" => "Turkish (Turkey)",
        "ar-SA" => "Arabic (Saudi Arabia)",
        "th-TH" => "Thai (Thailand)",
        "vi-VN" => "Vietnamese (Vietnam)",
        "id-ID" => "Indonesian (Indonesia)",
        "hi-IN" => "Hindi (India)",
        _ => return None,
    })
}

fn locale_display(locale: &str) -> &str {
    if let Some(d) = windows_voice_lang(locale) {
        return d;
    }
    if let Some(d) = windows_voice_lang_extra(locale) {
        return d;
    }
    locale
}

fn mac_voice_lang(name: &str) -> &'static str {
    match name {
        "Alex" => "en-US",
        "Samantha" => "en-US",
        "Fred" => "en-US",
        "Karen" => "en-AU",
        "Daniel" => "en-GB",
        "Moira" => "en-IE",
        "Tessa" => "en-ZA",
        "Victoria" => "en-US",
        "Ting-Ting" => "zh-CN",
        "Mei-Jia" => "zh-TW",
        "Sin-ji" => "zh-HK",
        "Kyoko" => "ja-JP",
        "Otoya" => "ja-JP",
        "Anna" => "de-DE",
        "Thomas" => "fr-FR",
        "Amelie" => "fr-CA",
        "Monica" => "es-ES",
        "Paulina" => "es-MX",
        "Alice" => "it-IT",
        "Luciana" => "pt-BR",
        "Joana" => "pt-PT",
        "Yuna" => "ko-KR",
        "Milena" => "ru-RU",
        "Zosia" => "pl-PL",
        "Xander" => "nl-NL",
        "Yelda" => "tr-TR",
        "Maged" => "ar-SA",
        "Kanya" => "th-TH",
        "Linh" => "vi-VN",
        "Damayanti" => "id-ID",
        "Lekha" => "hi-IN",
        "Rishi" => "en-IN",
        "Sara" => "da-DK",
        "Alva" => "sv-SE",
        "Satu" => "fi-FI",
        "Nora" => "nb-NO",
        _ => "",
    }
}

const MAC_VOICE_ORDER: [&str; 36] = [
    "Alex",
    "Samantha",
    "Fred",
    "Victoria",
    "Daniel",
    "Karen",
    "Moira",
    "Tessa",
    "Ting-Ting",
    "Mei-Jia",
    "Sin-ji",
    "Kyoko",
    "Otoya",
    "Anna",
    "Thomas",
    "Amelie",
    "Monica",
    "Paulina",
    "Alice",
    "Luciana",
    "Joana",
    "Yuna",
    "Milena",
    "Zosia",
    "Xander",
    "Yelda",
    "Maged",
    "Kanya",
    "Linh",
    "Damayanti",
    "Lekha",
    "Rishi",
    "Sara",
    "Alva",
    "Satu",
    "Nora",
];

fn linux_voice_lang(name: &str) -> &'static str {
    match name {
        "English (America)" => "en-US",
        "English (Great Britain)" => "en-GB",
        "Chinese (China)" => "zh-CN",
        "Japanese (Japan)" => "ja-JP",
        "German (Germany)" => "de-DE",
        "French (France)" => "fr-FR",
        "Spanish (Spain)" => "es-ES",
        "Russian (Russia)" => "ru-RU",
        "Korean (Korea)" => "ko-KR",
        "Portuguese (Brazil)" => "pt-BR",
        "Italian (Italy)" => "it-IT",
        _ => "",
    }
}

const LINUX_VOICE_ORDER: [&str; 11] = [
    "English (America)",
    "English (Great Britain)",
    "Chinese (China)",
    "Japanese (Japan)",
    "German (Germany)",
    "French (France)",
    "Spanish (Spain)",
    "Russian (Russia)",
    "Korean (Korea)",
    "Portuguese (Brazil)",
    "Italian (Italy)",
];

/// 生成某 OS + locale 下 getVoices() 该返回的列表。
#[must_use]
pub fn voices_for(os_type: &str, locale: &str) -> Vec<Voice> {
    let locale = if locale.is_empty() { "en-US" } else { locale };
    match os_type {
        "macos" => mac_voices(locale),
        "linux" => linux_voices(locale),
        _ => windows_voices(locale),
    }
}

fn windows_voice_for(locale: &str) -> Voice {
    let name = match windows_voice_name(locale) {
        Some(n) => n.to_string(),
        None => {
            let base = locale.split('-').next().unwrap_or("");
            let mut chars = base.chars();
            let head = chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_default();
            format!("Microsoft {head}{} Voice", chars.as_str())
        }
    };
    let disp = locale_display(locale);
    Voice {
        name: format!("{name} - {disp}"),
        lang: locale.to_string(),
        voice_uri: format!("{name} Desktop - {disp}"),
        local: true,
        default: false,
    }
}

fn windows_voices(locale: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::with_capacity(10);
    let mut primary = windows_voice_for(locale);
    primary.default = true;
    let primary_lang = primary.lang.clone();
    out.push(primary);
    let rest = [
        "en-US", "en-GB", "zh-CN", "ja-JP", "de-DE", "fr-FR", "es-ES", "ru-RU",
    ];
    for lc in rest {
        if out.len() >= 9 {
            break;
        }
        if lc == locale || lc == primary_lang {
            continue;
        }
        out.push(windows_voice_for(lc));
    }
    out
}

fn mac_voices(locale: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::with_capacity(12);
    for &n in &MAC_VOICE_ORDER {
        if mac_voice_lang(n) == locale {
            out.push(Voice {
                name: n.into(),
                lang: locale.into(),
                voice_uri: n.into(),
                local: true,
                default: true,
            });
            break;
        }
    }
    if out.is_empty() {
        let n = locale_display(locale).to_string();
        out.push(Voice {
            name: n.clone(),
            lang: locale.into(),
            voice_uri: n,
            local: true,
            default: true,
        });
    }
    for &n in &MAC_VOICE_ORDER {
        if out.len() >= 12 {
            break;
        }
        let lc = mac_voice_lang(n);
        if lc == locale {
            continue;
        }
        out.push(Voice {
            name: n.into(),
            lang: lc.into(),
            voice_uri: n.into(),
            local: true,
            default: false,
        });
    }
    out
}

fn linux_voices(locale: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::with_capacity(4);
    for &n in &LINUX_VOICE_ORDER {
        if linux_voice_lang(n) == locale {
            out.push(Voice {
                name: n.into(),
                lang: locale.into(),
                voice_uri: n.into(),
                local: true,
                default: true,
            });
            break;
        }
    }
    if out.is_empty() {
        let n = locale_display(locale).to_string();
        out.push(Voice {
            name: n.clone(),
            lang: locale.into(),
            voice_uri: n,
            local: true,
            default: true,
        });
    }
    for &n in &LINUX_VOICE_ORDER {
        if out.len() >= 4 {
            break;
        }
        if linux_voice_lang(n) == locale {
            continue;
        }
        out.push(Voice {
            name: n.into(),
            lang: linux_voice_lang(n).into(),
            voice_uri: n.into(),
            local: true,
            default: false,
        });
    }
    out
}

/// 抽出名字数组（`Fingerprint.SpeechVoices` 的旧形状）。
#[must_use]
pub fn voice_names(vs: &[Voice]) -> Vec<String> {
    vs.iter().map(|v| v.name.clone()).collect()
}
