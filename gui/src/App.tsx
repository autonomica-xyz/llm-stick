import { useEffect, useMemo, useState } from "react";
import {
  cancelMake,
  loadCountry,
  loadDrives,
  loadHost,
  loadProfiles,
  minStickBytes,
  onProgress,
  startMake,
} from "./lib/api";
import { FALLBACK_PROFILES, profileById } from "./lib/hardware";
import type {
  DetectedCountry,
  HardwareProfile,
  HostInfo,
  ProgressEvent,
  Step,
  UsbDrive,
  WifiConfig,
} from "./lib/types";
import { STEPS } from "./lib/types";
import { filterCountries, validateWifi } from "./lib/wifi";
import "./App.css";

const emptyWifi: WifiConfig = {
  enabled: false,
  ssid: "",
  password: "",
  country: "US",
};

export default function App() {
  const [step, setStep] = useState<Step>("Hardware");
  const [profiles, setProfiles] = useState<HardwareProfile[]>(FALLBACK_PROFILES);
  const [profileId, setProfileId] = useState("ram32");
  const [wifi, setWifi] = useState<WifiConfig>(emptyWifi);
  const [showPassword, setShowPassword] = useState(false);
  const [rememberWifi, setRememberWifi] = useState(false);
  const [countryQuery, setCountryQuery] = useState("");
  const [detected, setDetected] = useState<DetectedCountry | null>(null);
  const [drives, setDrives] = useState<UsbDrive[]>([]);
  const [driveId, setDriveId] = useState("");
  const [confirm, setConfirm] = useState("");
  const [dryRun, setDryRun] = useState(true);
  const [host, setHost] = useState<HostInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [logs, setLogs] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);

  const profile = profileById(profiles, profileId) ?? profiles[0];
  const selectedDrive = drives.find((d) => d.id === driveId);
  const wifiError = validateWifi(wifi);
  const countries = useMemo(
    () => filterCountries(detected?.countries ?? [], countryQuery),
    [detected, countryQuery],
  );

  useEffect(() => {
    loadProfiles().then(setProfiles).catch((e) => setError(String(e)));
    loadHost().then(setHost).catch(() => undefined);
    loadCountry()
      .then((info) => {
        setDetected(info);
        setWifi((w) => ({ ...w, country: info.code }));
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    if (!profile) return;
    refreshDrives();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profile?.id, dryRun]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    onProgress((event) => {
      setProgress(event);
      if (event.log) setLogs((prev) => [...prev.slice(-200), event.log as string]);
      if (event.done) {
        setBusy(false);
        if (event.error) setError(event.error);
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  async function refreshDrives() {
    if (!profile) return;
    setError(null);
    try {
      const list = await loadDrives(minStickBytes(profile), dryRun);
      setDrives(list);
      if (!list.some((d) => d.id === driveId && !d.tooSmall)) {
        const first = list.find((d) => !d.tooSmall);
        setDriveId(first?.id ?? "");
      }
    } catch (e) {
      setError(String(e));
    }
  }

  function canAdvance(): boolean {
    if (step === "Hardware") return Boolean(profile);
    if (step === "Network") return !wifiError;
    if (step === "USB stick") return Boolean(selectedDrive && !selectedDrive.tooSmall);
    return true;
  }

  function go(next: Step) {
    setError(null);
    if (next !== "Make") {
      setProgress(null);
      setLogs([]);
      setConfirm("");
    }
    setStep(next);
  }

  async function makeStick() {
    if (!profile || !selectedDrive) return;
    if (confirm.trim() !== selectedDrive.id) {
      setError(`Type ${selectedDrive.id} to confirm erasing that drive.`);
      return;
    }
    setBusy(true);
    setError(null);
    setLogs([]);
    setProgress({
      stage: "validate",
      percent: 1,
      message: dryRun ? "Starting dry run" : "Starting",
      done: false,
    });
    try {
      await startMake({
        profileId: profile.id,
        wifi: { ...wifi, country: wifi.country.trim().toUpperCase() },
        driveId: selectedDrive.id,
        confirm: confirm.trim(),
        dryRun,
        rememberWifi,
      });
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  }

  const stepIndex = STEPS.indexOf(step);

  return (
    <div className="shell">
      <header className="top">
        <div>
          <p className="eyebrow">autonomica.xyz</p>
          <h1>llm-stick</h1>
          <p className="lede">
            Build a bootable USB stick that starts a laptop into a local LLM server.
          </p>
        </div>
        <label className="dry">
          <input
            type="checkbox"
            checked={dryRun}
            onChange={(e) => setDryRun(e.currentTarget.checked)}
          />
          Dry run
          <span>Simulate writing. No USB stick is erased.</span>
        </label>
      </header>

      <nav className="steps" aria-label="Setup steps">
        {STEPS.map((name, i) => (
          <button
            key={name}
            className={name === step ? "step active" : i < stepIndex ? "step done" : "step"}
            onClick={() => go(name)}
            type="button"
          >
            <span>{i + 1}</span>
            {name}
          </button>
        ))}
      </nav>

      {error && (
        <div className="banner error" role="alert">
          {error}
        </div>
      )}

      <main className="panel">
        {step === "Hardware" && profile && (
          <section>
            <h2>What machine will boot this stick?</h2>
            <p className="hint">
              The stick is CPU-only and needs x86-64 UEFI. Pick the RAM of the machine that
              will boot it. The GPU is not used.
            </p>
            <div className="cards">
              {profiles.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={p.id === profileId ? "card selected" : "card"}
                  onClick={() => setProfileId(p.id)}
                >
                  <strong>{p.title}</strong>
                  <span>{p.summary}</span>
                  <em>
                    {p.ramGb} GB RAM · {p.minStickGb} GB stick · image ~{p.imageGbApprox} GB
                  </em>
                </button>
              ))}
            </div>
            <dl className="specs">
              <div>
                <dt>Recommended model</dt>
                <dd>{profile.recommendedModel}</dd>
              </div>
              <div>
                <dt>CPU</dt>
                <dd>{profile.cpu}</dd>
              </div>
              <div>
                <dt>GPU</dt>
                <dd>{profile.gpu}</dd>
              </div>
              <div>
                <dt>Firmware</dt>
                <dd>{profile.firmware}</dd>
              </div>
              <div>
                <dt>Network</dt>
                <dd>{profile.network}</dd>
              </div>
            </dl>
            <p className="notes">{profile.notes}</p>
          </section>
        )}

        {step === "Network" && (
          <section>
            <h2>Network at boot</h2>
            <p className="hint">
              Wired Ethernet always works. Turn Wi-Fi on if the laptop that boots the stick
              should join a wireless network. The password is stored on the stick and is never
              written to the log. A network can also be picked on the stick's own screen, with
              the W key.
            </p>
            <label className="toggle">
              <input
                type="checkbox"
                checked={wifi.enabled}
                onChange={(e) => setWifi({ ...wifi, enabled: e.currentTarget.checked })}
              />
              <span>Configure Wi-Fi</span>
            </label>
            {wifi.enabled && (
              <div className="form">
                <label>
                  Network name (SSID)
                  <input
                    value={wifi.ssid}
                    onChange={(e) => setWifi({ ...wifi, ssid: e.currentTarget.value })}
                    autoComplete="off"
                  />
                </label>
                <label>
                  Password
                  <div className="password">
                    <input
                      type={showPassword ? "text" : "password"}
                      value={wifi.password}
                      onChange={(e) => setWifi({ ...wifi, password: e.currentTarget.value })}
                      autoComplete="new-password"
                    />
                    <button type="button" onClick={() => setShowPassword((v) => !v)}>
                      {showPassword ? "Hide" : "Show"}
                    </button>
                  </div>
                </label>
                <div className="country-field">
                  <span>Country</span>
                  <p className="selected-country">
                    Selected: <strong>{wifi.country.toUpperCase()}</strong>
                    {detected?.countries.find((c) => c.code === wifi.country.toUpperCase())
                      ?.name
                      ? ` · ${detected?.countries.find((c) => c.code === wifi.country.toUpperCase())?.name}`
                      : ""}
                  </p>
                  <input
                    value={countryQuery}
                    onChange={(e) => setCountryQuery(e.currentTarget.value)}
                    placeholder="Search country"
                    aria-label="Search country"
                  />
                  <div className="country-list" role="listbox" aria-label="Country">
                    {countries.map((c) => (
                      <button
                        key={c.code}
                        type="button"
                        role="option"
                        aria-selected={wifi.country.toUpperCase() === c.code}
                        className={
                          wifi.country.toUpperCase() === c.code
                            ? "country selected"
                            : "country"
                        }
                        onClick={() => setWifi({ ...wifi, country: c.code })}
                      >
                        {c.code} · {c.name}
                      </button>
                    ))}
                  </div>
                  <small>
                    Detected {detected?.code ?? wifi.country} from {detected?.source ?? "defaults"}.
                    Override it if the stick will boot in another country.
                  </small>
                </div>
                {wifiError && <p className="field-error">{wifiError}</p>}
              </div>
            )}
            <label className="toggle">
              <input
                type="checkbox"
                checked={rememberWifi}
                onChange={(e) => setRememberWifi(e.currentTarget.checked)}
              />
              <span>Remember Wi-Fi networks joined on the stick</span>
            </label>
            <p className="hint">
              Adds a small partition that the stick writes to. Networks picked on its screen are
              saved there, their passwords as plain text, and joined again at the next boot.
              Without it the stick is never written to, and a network picked on its screen is
              forgotten when the machine is switched off.
            </p>
          </section>
        )}

        {step === "USB stick" && (
          <section>
            <div className="row-head">
              <h2>Choose the USB stick</h2>
              <button type="button" onClick={() => refreshDrives()}>
                Refresh
              </button>
            </div>
            <p className="hint">
              Internal and system disks are hidden. The selected profile needs at least{" "}
              {profile?.minStickGb} GB.
              {dryRun ? " Dry run lists simulated sticks so you can try the flow." : ""}
            </p>
            <div className="drives">
              {drives.length === 0 && <p>No removable USB drives found. Plug one in and refresh.</p>}
              {drives.map((d) => (
                <button
                  key={d.id}
                  type="button"
                  disabled={d.tooSmall}
                  className={d.id === driveId ? "drive selected" : "drive"}
                  onClick={() => setDriveId(d.id)}
                >
                  <strong>
                    {d.vendor} {d.model}
                  </strong>
                  <span>
                    {d.id} · {d.sizeLabel} · {d.transport.toUpperCase()}
                  </span>
                  <em>
                    {d.mountpoints.length
                      ? `Mounted at ${d.mountpoints.join(", ")}`
                      : "Not mounted"}
                    {d.tooSmall ? " · too small for this profile" : ""}
                  </em>
                </button>
              ))}
            </div>
          </section>
        )}

        {step === "Make" && profile && (
          <section>
            <h2>Make the stick</h2>
            <ul className="review">
              <li>
                <span>Hardware</span>
                <strong>{profile.title}</strong>
              </li>
              <li>
                <span>Model</span>
                <strong>{profile.recommendedModel}</strong>
              </li>
              <li>
                <span>Wi-Fi</span>
                <strong>
                  {wifi.enabled
                    ? `${wifi.ssid} (${wifi.country.toUpperCase()})`
                    : "Not set: wired Ethernet, or picked on the stick's screen"}
                </strong>
              </li>
              <li>
                <span>Networks joined on the stick</span>
                <strong>
                  {rememberWifi ? "Saved on the stick" : "Forgotten at power-off"}
                </strong>
              </li>
              <li>
                <span>USB stick</span>
                <strong>
                  {selectedDrive
                    ? `${selectedDrive.id} · ${selectedDrive.sizeLabel} · ${selectedDrive.vendor} ${selectedDrive.model}`
                    : "None selected"}
                </strong>
              </li>
              <li>
                <span>Mode</span>
                <strong>{dryRun ? "Dry run" : "Write the USB stick"}</strong>
              </li>
            </ul>
            {host && (
              <p className="hint">
                This computer: {host.os}/{host.arch}.{" "}
                {host.canBuild
                  ? "This host can build a stick image."
                  : "Building an image needs Ubuntu; this app can still write a prepared image."}
              </p>
            )}
            <label className="confirm">
              <span>
                Type <code>{selectedDrive?.id ?? "the drive id"}</code> ({selectedDrive?.sizeLabel ?? ""})
                to confirm. Everything on that drive will be erased
                {dryRun ? " in a real write; this dry run will not erase it" : ""}.
              </span>
              <input
                value={confirm}
                onChange={(e) => setConfirm(e.currentTarget.value)}
                placeholder={selectedDrive?.id}
                autoComplete="off"
              />
            </label>
            {progress && (
              <div className="progress-block">
                <div className="progress-meta">
                  <span>{progress.stage}</span>
                  <span>{progress.percent}%</span>
                </div>
                <div className="bar">
                  <div style={{ width: `${progress.percent}%` }} />
                </div>
                <p>{progress.message}</p>
              </div>
            )}
            <pre className="logs" aria-live="polite">
              {logs.length ? logs.join("\n") : "Logs appear here. Passwords are redacted."}
            </pre>
            <div className="actions">
              <button
                type="button"
                className="primary"
                disabled={busy || !selectedDrive || confirm.trim() !== selectedDrive.id}
                onClick={() => makeStick()}
              >
                {busy ? "Working…" : dryRun ? "Run dry make" : "Make stick"}
              </button>
              <button type="button" disabled={!busy} onClick={() => cancelMake()}>
                Cancel
              </button>
            </div>
          </section>
        )}
      </main>

      <footer className="nav">
        <button
          type="button"
          disabled={stepIndex === 0}
          onClick={() => go(STEPS[stepIndex - 1])}
        >
          Back
        </button>
        <button
          type="button"
          className="primary"
          disabled={stepIndex === STEPS.length - 1 || !canAdvance()}
          onClick={() => go(STEPS[stepIndex + 1])}
        >
          Continue
        </button>
      </footer>
    </div>
  );
}
