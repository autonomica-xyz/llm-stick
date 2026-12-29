import type { WifiConfig } from "./types";

export function validateWifi(wifi: WifiConfig): string | null {
  if (!wifi.enabled) return null;
  const ssid = wifi.ssid.trim();
  if (!ssid) return "Enter the Wi-Fi network name (SSID).";
  if (ssid.length > 32) return "SSID must be 32 characters or fewer.";
  if (wifi.password.length > 63) return "Wi-Fi password must be 63 characters or fewer.";
  if (wifi.password && wifi.password.length < 8) {
    return "WPA2 passwords are at least 8 characters. Leave the password empty for an open network.";
  }
  const country = wifi.country.trim().toUpperCase();
  if (!/^[A-Z]{2}$/.test(country)) {
    return "Country must be an ISO-3166-1 alpha-2 code, such as US or DE.";
  }
  return null;
}

export function redactSecrets(text: string, secrets: string[]): string {
  let out = text.replace(
    /(WIFI_PSK|psk|password)\s*[=:]\s*("?)([^"\s]+)\2/gi,
    (_m, key: string, quote: string) => `${key}=${quote}********${quote}`,
  );
  for (const secret of secrets) {
    if (secret) out = out.split(secret).join("********");
  }
  return out;
}

export function filterCountries<T extends { code: string; name: string }>(
  countries: T[],
  query: string,
): T[] {
  const q = query.trim().toLowerCase();
  if (!q) return countries;
  return countries.filter(
    (c) => c.code.toLowerCase().includes(q) || c.name.toLowerCase().includes(q),
  );
}
