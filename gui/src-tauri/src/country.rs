use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryInfo {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct CountryHints {
    pub wifi_reg: Option<String>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    pub windows_geo: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedCountry {
    pub code: String,
    pub source: String,
    pub countries: Vec<CountryInfo>,
}

pub fn detect_country() -> DetectedCountry {
    detect_from_hints(&collect_hints())
}

pub fn detect_from_hints(hints: &CountryHints) -> DetectedCountry {
    let countries = country_list();
    if let Some(code) = hints.wifi_reg.as_deref().and_then(normalize_country) {
        return DetectedCountry {
            code,
            source: "Wi-Fi regulatory domain".into(),
            countries,
        };
    }
    if let Some(code) = hints.windows_geo.as_deref().and_then(normalize_country) {
        return DetectedCountry {
            code,
            source: "operating system region".into(),
            countries,
        };
    }
    if let Some(code) = hints.locale.as_deref().and_then(country_from_locale) {
        return DetectedCountry {
            code,
            source: "system locale".into(),
            countries,
        };
    }
    if let Some(code) = hints
        .timezone
        .as_deref()
        .and_then(|tz| country_from_timezone(tz, &zone_tab()))
    {
        return DetectedCountry {
            code,
            source: "time zone".into(),
            countries,
        };
    }
    DetectedCountry {
        code: "US".into(),
        source: "fallback".into(),
        countries,
    }
}

pub fn collect_hints() -> CountryHints {
    CountryHints {
        wifi_reg: detect_wifi_reg(),
        locale: detect_locale(),
        timezone: detect_timezone(),
        windows_geo: detect_windows_geo(),
    }
}

pub fn normalize_country(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_uppercase();
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) && code != "00" {
        Some(code)
    } else {
        None
    }
}

pub fn country_from_locale(locale: &str) -> Option<String> {
    let cleaned = locale.trim().replace('-', "_");
    let mut parts = cleaned.split(['.', '@']);
    let base = parts.next().unwrap_or("");
    let mut segs = base.split('_');
    let _lang = segs.next()?;
    let region = segs.next()?;
    normalize_country(region)
}

pub fn parse_iw_reg(output: &str) -> Option<String> {
    for line in output.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("country ") {
            let code = rest.split(':').next().unwrap_or("").trim();
            if let Some(c) = normalize_country(code) {
                return Some(c);
            }
        }
    }
    None
}

pub fn parse_zone_tab(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 3 {
            if let Some(code) = normalize_country(cols[0]) {
                map.insert(cols[2].to_string(), code);
            }
        }
    }
    map
}

pub fn country_from_timezone(tz: &str, zones: &BTreeMap<String, String>) -> Option<String> {
    let tz = tz.trim().trim_start_matches(':');
    if let Some(code) = zones.get(tz) {
        return Some(code.clone());
    }
    timezone_fallback(tz)
}

fn timezone_fallback(tz: &str) -> Option<String> {
    let pairs = [
        ("America/New_York", "US"),
        ("America/Chicago", "US"),
        ("America/Denver", "US"),
        ("America/Los_Angeles", "US"),
        ("America/Phoenix", "US"),
        ("America/Toronto", "CA"),
        ("America/Vancouver", "CA"),
        ("Europe/London", "GB"),
        ("Europe/Dublin", "IE"),
        ("Europe/Berlin", "DE"),
        ("Europe/Paris", "FR"),
        ("Europe/Ljubljana", "SI"),
        ("Europe/Zagreb", "HR"),
        ("Europe/Vienna", "AT"),
        ("Europe/Rome", "IT"),
        ("Europe/Madrid", "ES"),
        ("Europe/Amsterdam", "NL"),
        ("Europe/Brussels", "BE"),
        ("Europe/Zurich", "CH"),
        ("Europe/Stockholm", "SE"),
        ("Europe/Oslo", "NO"),
        ("Europe/Copenhagen", "DK"),
        ("Europe/Helsinki", "FI"),
        ("Europe/Warsaw", "PL"),
        ("Europe/Prague", "CZ"),
        ("Europe/Budapest", "HU"),
        ("Australia/Sydney", "AU"),
        ("Pacific/Auckland", "NZ"),
        ("Asia/Tokyo", "JP"),
        ("Asia/Seoul", "KR"),
        ("Asia/Shanghai", "CN"),
        ("Asia/Kolkata", "IN"),
        ("Asia/Singapore", "SG"),
        ("UTC", "US"),
        ("Etc/UTC", "US"),
    ];
    pairs
        .iter()
        .find(|(name, _)| *name == tz)
        .map(|(_, code)| (*code).to_string())
}

fn zone_tab() -> BTreeMap<String, String> {
    for path in [
        "/usr/share/zoneinfo/zone.tab",
        "/usr/share/zoneinfo/zone1970.tab",
    ] {
        if let Ok(text) = fs::read_to_string(path) {
            let map = parse_zone_tab(&text);
            if !map.is_empty() {
                return map;
            }
        }
    }
    BTreeMap::new()
}

fn detect_wifi_reg() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("iw").args(["reg", "get"]).output() {
            if out.status.success() {
                if let Some(code) = parse_iw_reg(&String::from_utf8_lossy(&out.stdout)) {
                    return Some(code);
                }
            }
        }
        if let Ok(text) = fs::read_to_string("/sys/module/cfg80211/parameters/ieee80211_regdom") {
            return normalize_country(&text);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("defaults")
            .args(["read", "/Library/Preferences/SystemConfiguration/com.apple.airport.preferences"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for token in text.split(|c: char| !c.is_ascii_alphabetic()) {
                if token.len() == 2 {
                    if let Some(code) = normalize_country(token) {
                        if country_list().iter().any(|c| c.code == code) {
                            return Some(code);
                        }
                    }
                }
            }
        }
    }
    None
}

fn detect_locale() -> Option<String> {
    for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            if !val.is_empty() && val != "C" && val != "POSIX" {
                return Some(val);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("defaults")
            .args(["read", "-g", "AppleLocale"])
            .output()
        {
            let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-Culture).Name",
            ])
            .output()
        {
            let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

fn detect_timezone() -> Option<String> {
    if let Ok(tz) = std::env::var("TZ") {
        if !tz.is_empty() {
            return Some(tz);
        }
    }
    if let Ok(link) = fs::read_link("/etc/localtime") {
        let text = link.to_string_lossy();
        if let Some(idx) = text.find("zoneinfo/") {
            return Some(text[idx + 9..].to_string());
        }
    }
    if let Ok(text) = fs::read_to_string("/etc/timezone") {
        let tz = text.trim();
        if !tz.is_empty() {
            return Some(tz.to_string());
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("systemsetup")
            .args(["-gettimezone"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(tz) = text.split(':').nth(1) {
                return Some(tz.trim().to_string());
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args(["-NoProfile", "-Command", "(Get-TimeZone).Id"])
            .output()
        {
            let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if let Some(iana) = windows_tz_to_iana(&id) {
                return Some(iana.into());
            }
        }
    }
    None
}

fn detect_windows_geo() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-WinHomeLocation).HomeLocation",
            ])
            .output()
        {
            return normalize_country(&String::from_utf8_lossy(&out.stdout));
        }
    }
    None
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_tz_to_iana(id: &str) -> Option<&'static str> {
    Some(match id {
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        "GMT Standard Time" => "Europe/London",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Romance Standard Time" => "Europe/Paris",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Central European Standard Time" => "Europe/Warsaw",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        _ => return None,
    })
}

pub fn country_list() -> Vec<CountryInfo> {
    COUNTRIES
        .iter()
        .map(|(code, name)| CountryInfo {
            code: (*code).into(),
            name: (*name).into(),
        })
        .collect()
}

const COUNTRIES: &[(&str, &str)] = &[
    ("AD", "Andorra"),
    ("AE", "United Arab Emirates"),
    ("AR", "Argentina"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("BE", "Belgium"),
    ("BG", "Bulgaria"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CH", "Switzerland"),
    ("CL", "Chile"),
    ("CN", "China"),
    ("CO", "Colombia"),
    ("CZ", "Czechia"),
    ("DE", "Germany"),
    ("DK", "Denmark"),
    ("EE", "Estonia"),
    ("ES", "Spain"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GB", "United Kingdom"),
    ("GR", "Greece"),
    ("HK", "Hong Kong"),
    ("HR", "Croatia"),
    ("HU", "Hungary"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IN", "India"),
    ("IS", "Iceland"),
    ("IT", "Italy"),
    ("JP", "Japan"),
    ("KR", "South Korea"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("LV", "Latvia"),
    ("MX", "Mexico"),
    ("MY", "Malaysia"),
    ("NL", "Netherlands"),
    ("NO", "Norway"),
    ("NZ", "New Zealand"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("RO", "Romania"),
    ("RS", "Serbia"),
    ("SE", "Sweden"),
    ("SG", "Singapore"),
    ("SI", "Slovenia"),
    ("SK", "Slovakia"),
    ("TH", "Thailand"),
    ("TR", "Turkey"),
    ("TW", "Taiwan"),
    ("UA", "Ukraine"),
    ("US", "United States"),
    ("VN", "Vietnam"),
    ("ZA", "South Africa"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_reg_beats_locale_and_timezone() {
        let hints = CountryHints {
            wifi_reg: Some("DE".into()),
            locale: Some("en_US.UTF-8".into()),
            timezone: Some("America/New_York".into()),
            windows_geo: None,
        };
        let got = detect_from_hints(&hints);
        assert_eq!(got.code, "DE");
        assert_eq!(got.source, "Wi-Fi regulatory domain");
    }

    #[test]
    fn locale_used_when_no_regdom() {
        let hints = CountryHints {
            wifi_reg: Some("00".into()),
            locale: Some("sl_SI.UTF-8".into()),
            timezone: Some("Europe/Berlin".into()),
            windows_geo: None,
        };
        let got = detect_from_hints(&hints);
        assert_eq!(got.code, "SI");
        assert_eq!(got.source, "system locale");
    }

    #[test]
    fn timezone_used_when_locale_has_no_region() {
        let hints = CountryHints {
            wifi_reg: None,
            locale: Some("C.UTF-8".into()),
            timezone: Some("Europe/Ljubljana".into()),
            windows_geo: None,
        };
        let got = detect_from_hints(&hints);
        assert_eq!(got.code, "SI");
        assert_eq!(got.source, "time zone");
    }

    #[test]
    fn parses_iw_reg_output() {
        let text = "global\ncountry DE: DFS-ETSI\n\tphy#0\ncountry DE: DFS-ETSI\n";
        assert_eq!(parse_iw_reg(text).as_deref(), Some("DE"));
    }

    #[test]
    fn parses_zone_tab() {
        let text = "# comment\nSI\t+4603+01431\tEurope/Ljubljana\nUS\t+404251-0740023\tAmerica/New_York\tEastern\n";
        let map = parse_zone_tab(text);
        assert_eq!(map.get("Europe/Ljubljana").map(String::as_str), Some("SI"));
        assert_eq!(
            country_from_timezone("America/New_York", &map).as_deref(),
            Some("US")
        );
    }

    #[test]
    fn locale_parser_handles_dash_and_codeset() {
        assert_eq!(country_from_locale("en-GB").as_deref(), Some("GB"));
        assert_eq!(country_from_locale("pt_BR.UTF-8").as_deref(), Some("BR"));
        assert_eq!(country_from_locale("en_US.UTF-8").as_deref(), Some("US"));
    }
}
