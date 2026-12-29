import { describe, expect, it } from "vitest";
import { FALLBACK_PROFILES, minStickBytes, profileById } from "./hardware";
import { filterCountries, redactSecrets, validateWifi } from "./wifi";

describe("hardware profiles", () => {
  it("maps 16 GB machines to the 2-bit quant and a 32 GB stick", () => {
    const p = profileById(FALLBACK_PROFILES, "ram16")!;
    expect(p.quants).toEqual(["UD-IQ2_XXS"]);
    expect(p.minStickGb).toBe(32);
    expect(minStickBytes(p)).toBe(32_000_000_000);
  });

  it("maps the default 32 GB profile to both quants", () => {
    const p = profileById(FALLBACK_PROFILES, "ram32")!;
    expect(p.quants).toEqual(["UD-Q4_K_XL", "UD-IQ2_XXS"]);
    expect(p.minStickGb).toBe(64);
  });
});

describe("wifi validation and redaction", () => {
  it("requires ssid and country when enabled", () => {
    expect(
      validateWifi({ enabled: true, ssid: "", password: "12345678", country: "US" }),
    ).toMatch(/SSID/);
    expect(
      validateWifi({ enabled: true, ssid: "Cafe", password: "short", country: "US" }),
    ).toMatch(/8 characters/);
    expect(
      validateWifi({ enabled: true, ssid: "Cafe", password: "12345678", country: "USA" }),
    ).toMatch(/alpha-2/);
    expect(
      validateWifi({ enabled: true, ssid: "Cafe", password: "12345678", country: "de" }),
    ).toBeNull();
  });

  it("never leaves a password in log text", () => {
    const red = redactSecrets("WIFI_PSK=hunter2 password=hunter2", ["hunter2"]);
    expect(red).not.toContain("hunter2");
    expect(red).toContain("********");
  });

  it("filters the country dropdown", () => {
    const list = [
      { code: "DE", name: "Germany" },
      { code: "SI", name: "Slovenia" },
    ];
    expect(filterCountries(list, "slov").map((c) => c.code)).toEqual(["SI"]);
  });
});
