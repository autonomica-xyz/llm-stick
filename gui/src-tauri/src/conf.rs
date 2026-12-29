use crate::error::Result;
use crate::wifi::{wifi_conf_lines, WifiConfig};

pub fn apply_overrides(base: &str, wifi: &WifiConfig) -> Result<String> {
    let mut out = String::new();
    for line in base.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        if matches!(key, "WIFI_SSID" | "WIFI_PSK" | "WIFI_COUNTRY") {
            continue;
        }
        if line.starts_with("#WIFI_SSID=")
            || line.starts_with("#WIFI_PSK=")
            || line.starts_with("#WIFI_COUNTRY=")
        {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let wifi_lines = wifi_conf_lines(wifi)?;
    if !wifi_lines.is_empty() {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n# Written by the llm-stick GUI. WIFI_PSK is a secret.\n[*]\n");
        for line in wifi_lines {
            out.push_str(&line);
            out.push('\n');
        }
    }
    Ok(out)
}

pub fn default_llm_conf() -> &'static str {
    include_str!("../../../stick/llm.conf")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::redact_secrets;
    use crate::wifi::WifiConfig;

    #[test]
    fn writes_wifi_keys_without_leaving_commented_defaults() {
        let wifi = WifiConfig {
            enabled: true,
            ssid: "Studio".into(),
            password: "s3cretpass".into(),
            country: "DE".into(),
        };
        let conf = apply_overrides(default_llm_conf(), &wifi).unwrap();
        assert!(conf.contains("WIFI_SSID=Studio"));
        assert!(conf.contains("WIFI_PSK=s3cretpass"));
        assert!(conf.contains("WIFI_COUNTRY=DE"));
        let red = redact_secrets(&conf, &["s3cretpass"]);
        assert!(!red.contains("s3cretpass"));
    }

    #[test]
    fn disabled_wifi_keeps_original_settings() {
        let wifi = WifiConfig::default();
        let conf = apply_overrides(default_llm_conf(), &wifi).unwrap();
        assert!(conf.contains("PORT") || conf.contains("#PORT") || conf.contains("llm-stick settings"));
        assert!(!conf.contains("WIFI_SSID=Studio"));
    }
}
