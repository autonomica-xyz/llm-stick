use crate::error::{AppError, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WifiConfig {
    pub enabled: bool,
    pub ssid: String,
    pub password: String,
    pub country: String,
}

impl WifiConfig {
    pub fn validate(&self) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let ssid = self.ssid.trim();
        if ssid.is_empty() {
            return Err(AppError::msg("Enter the Wi-Fi network name (SSID)."));
        }
        if ssid.len() > 32 {
            return Err(AppError::msg("SSID must be 32 characters or fewer."));
        }
        if self.password.len() > 63 {
            return Err(AppError::msg("Wi-Fi password must be 63 characters or fewer."));
        }
        if !self.password.is_empty() && self.password.len() < 8 {
            return Err(AppError::msg("WPA2 passwords are at least 8 characters. Leave the password empty for an open network."));
        }
        let country = self.country.trim().to_ascii_uppercase();
        if country.len() != 2 || !country.chars().all(|c| c.is_ascii_alphabetic()) {
            return Err(AppError::msg("Country must be an ISO-3166-1 alpha-2 code, such as US or DE."));
        }
        Ok(())
    }
}

pub fn escape_conf_value(value: &str) -> String {
    value.replace(['\n', '\r'], "")
}

pub fn wifi_conf_lines(cfg: &WifiConfig) -> Result<Vec<String>> {
    cfg.validate()?;
    if !cfg.enabled {
        return Ok(Vec::new());
    }
    Ok(vec![
        format!("WIFI_SSID={}", escape_conf_value(cfg.ssid.trim())),
        format!("WIFI_PSK={}", escape_conf_value(&cfg.password)),
        format!("WIFI_COUNTRY={}", cfg.country.trim().to_ascii_uppercase()),
    ])
}

pub fn wpa_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn wpa_supplicant_conf(cfg: &WifiConfig) -> Result<String> {
    cfg.validate()?;
    if !cfg.enabled {
        return Ok(String::new());
    }
    let mut out = String::from("ctrl_interface=/run/wpa\n");
    out.push_str(&format!(
        "country={}\n",
        cfg.country.trim().to_ascii_uppercase()
    ));
    out.push_str("network={\n");
    out.push_str(&format!("    ssid=\"{}\"\n", wpa_escape(cfg.ssid.trim())));
    if cfg.password.is_empty() {
        out.push_str("    key_mgmt=NONE\n");
    } else {
        out.push_str(&format!("    psk=\"{}\"\n", wpa_escape(&cfg.password)));
    }
    out.push_str("}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redact::redact_secrets;

    fn sample() -> WifiConfig {
        WifiConfig {
            enabled: true,
            ssid: "Cafe WiFi".into(),
            password: "correcthorse".into(),
            country: "si".into(),
        }
    }

    #[test]
    fn generates_llm_conf_keys() {
        let lines = wifi_conf_lines(&sample()).unwrap();
        assert_eq!(
            lines,
            vec![
                "WIFI_SSID=Cafe WiFi",
                "WIFI_PSK=correcthorse",
                "WIFI_COUNTRY=SI"
            ]
        );
    }

    #[test]
    fn disabled_wifi_emits_nothing() {
        let mut cfg = sample();
        cfg.enabled = false;
        assert!(wifi_conf_lines(&cfg).unwrap().is_empty());
    }

    #[test]
    fn rejects_short_password() {
        let mut cfg = sample();
        cfg.password = "short".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn open_network_allows_empty_password() {
        let mut cfg = sample();
        cfg.password.clear();
        cfg.validate().unwrap();
        let wpa = wpa_supplicant_conf(&cfg).unwrap();
        assert!(wpa.contains("key_mgmt=NONE"));
        assert!(!wpa.contains("psk="));
    }

    #[test]
    fn wpa_conf_escapes_quotes_and_redacts() {
        let mut cfg = sample();
        cfg.ssid = r#"Lab "A""#.into();
        cfg.password = r#"p@ss"word"#.into();
        let wpa = wpa_supplicant_conf(&cfg).unwrap();
        assert!(wpa.contains(r#"ssid="Lab \"A\"""#));
        let red = redact_secrets(&wpa, &[&cfg.password]);
        assert!(!red.contains("p@ss"));
        assert!(red.contains("********"));
    }
}
