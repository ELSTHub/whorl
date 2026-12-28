//! 国家名 → 两位国家码（由 `whorl-server::wire` 下沉，供 HTTP API / MCP / 风控共用）。

/// Go `countryCode`：把 ip-api 的国家名折成两位国家码。
pub fn country_code(country: &str) -> String {
    let c = country.trim();
    if c.is_empty() {
        return String::new();
    }
    if c.len() == 2 && c.to_uppercase() == c {
        return c.to_string();
    }
    for (name, code) in COUNTRY_CODES {
        if *name == c {
            return (*code).to_string();
        }
    }
    String::new()
}

const COUNTRY_CODES: &[(&str, &str)] = &[
    ("United States", "US"),
    ("美国", "US"),
    ("Germany", "DE"),
    ("德国", "DE"),
    ("United Kingdom", "GB"),
    ("英国", "GB"),
    ("Japan", "JP"),
    ("日本", "JP"),
    ("Singapore", "SG"),
    ("新加坡", "SG"),
    ("Hong Kong", "HK"),
    ("香港", "HK"),
    ("South Korea", "KR"),
    ("韩国", "KR"),
    ("Netherlands", "NL"),
    ("荷兰", "NL"),
    ("France", "FR"),
    ("法国", "FR"),
    ("Canada", "CA"),
    ("加拿大", "CA"),
    ("Brazil", "BR"),
    ("巴西", "BR"),
    ("India", "IN"),
    ("印度", "IN"),
    ("Taiwan", "TW"),
    ("台湾", "TW"),
    ("Australia", "AU"),
    ("澳大利亚", "AU"),
    ("Russia", "RU"),
    ("俄罗斯", "RU"),
    ("Turkey", "TR"),
    ("土耳其", "TR"),
    ("Vietnam", "VN"),
    ("越南", "VN"),
    ("Thailand", "TH"),
    ("泰国", "TH"),
    ("Malaysia", "MY"),
    ("马来西亚", "MY"),
    ("Indonesia", "ID"),
    ("印度尼西亚", "ID"),
    ("Spain", "ES"),
    ("西班牙", "ES"),
    ("Italy", "IT"),
    ("意大利", "IT"),
];
