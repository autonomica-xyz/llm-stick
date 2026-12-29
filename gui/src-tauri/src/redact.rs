/// Redact Wi-Fi secrets from logs, command lines, and crash text.
pub fn redact_secrets(input: &str, secrets: &[&str]) -> String {
    let mut out = redact_patterns(input);
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(secret, "********");
        }
    }
    out
}

pub fn redact_patterns(input: &str) -> String {
    let mut out = input.to_string();
    for key in ["WIFI_PSK", "psk", "PSK", "password", "Password", "PASSWORD"] {
        out = redact_key_values(&out, key);
    }
    out
}

fn redact_key_values(input: &str, key: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let key_l = key.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(rel) = lower[i..].find(&key_l) {
            let start = i + rel;
            result.push_str(&input[i..start]);
            result.push_str(&input[start..start + key.len()]);
            let mut j = start + key.len();
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                result.push(bytes[j] as char);
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                result.push(bytes[j] as char);
                j += 1;
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    result.push(bytes[j] as char);
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    result.push(quote as char);
                    j += 1;
                    while j < bytes.len() && bytes[j] != quote {
                        j += 1;
                    }
                    result.push_str("********");
                    if j < bytes.len() {
                        result.push(quote as char);
                        j += 1;
                    }
                } else {
                    while j < bytes.len() && bytes[j] != b'\n' && bytes[j] != b'\r' && bytes[j] != b' ' {
                        j += 1;
                    }
                    result.push_str("********");
                }
                i = j;
                continue;
            }
            i = start + key.len();
            continue;
        } else {
            result.push_str(&input[i..]);
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_wifi_psk_assignment() {
        let raw = "WIFI_SSID=Cafe\nWIFI_PSK=super-secret\nWIFI_COUNTRY=SI\n";
        let red = redact_secrets(raw, &["super-secret"]);
        assert!(!red.contains("super-secret"));
        assert!(red.contains("WIFI_PSK=********"));
        assert!(red.contains("WIFI_SSID=Cafe"));
    }

    #[test]
    fn redacts_quoted_psk_in_wpa_conf() {
        let raw = "network={\n    ssid=\"Cafe\"\n    psk=\"hunter2\"\n}\n";
        let red = redact_patterns(raw);
        assert!(!red.contains("hunter2"));
        assert!(red.contains("psk=\"********\""));
    }

    #[test]
    fn redacts_password_cli_flag() {
        let raw = "make --password hunter2 --ssid Cafe";
        let red = redact_secrets(raw, &["hunter2"]);
        assert!(!red.contains("hunter2"));
    }
}
