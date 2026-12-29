import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { FALLBACK_PROFILES, minStickBytes } from "./hardware";
import type {
  DetectedCountry,
  HardwareProfile,
  HostInfo,
  MakeRequest,
  ProgressEvent,
  UsbDrive,
} from "./types";
import { redactSecrets } from "./wifi";

const MOCK_DRIVES: UsbDrive[] = [
  {
    id: "sim-kingston",
    path: "/dev/sim-kingston",
    vendor: "Kingston",
    model: "DataTraveler 70",
    sizeBytes: 64_000_000_000,
    sizeLabel: "64.0 GB",
    removable: true,
    transport: "usb",
    mountpoints: [],
    system: false,
    tooSmall: false,
  },
  {
    id: "sim-sandisk",
    path: "/dev/sim-sandisk",
    vendor: "SanDisk",
    model: "Ultra USB 3.0",
    sizeBytes: 32_000_000_000,
    sizeLabel: "32.0 GB",
    removable: true,
    transport: "usb",
    mountpoints: ["/media/sandisk"],
    system: false,
    tooSmall: false,
  },
  {
    id: "sim-small",
    path: "/dev/sim-small",
    vendor: "Generic",
    model: "8GB Flash",
    sizeBytes: 8_000_000_000,
    sizeLabel: "8.0 GB",
    removable: true,
    transport: "usb",
    mountpoints: [],
    system: false,
    tooSmall: true,
  },
];

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function loadProfiles(): Promise<HardwareProfile[]> {
  if (!inTauri()) return FALLBACK_PROFILES;
  return invoke<HardwareProfile[]>("hardware_profiles");
}

export async function loadCountry(): Promise<DetectedCountry> {
  if (!inTauri()) {
    return {
      code: "US",
      source: "browser preview",
      countries: [
        { code: "DE", name: "Germany" },
        { code: "GB", name: "United Kingdom" },
        { code: "SI", name: "Slovenia" },
        { code: "SK", name: "Slovakia" },
        { code: "US", name: "United States" },
      ],
    };
  }
  return invoke<DetectedCountry>("detect_wifi_country");
}

export async function loadDrives(minBytes: number, dryRun: boolean): Promise<UsbDrive[]> {
  if (!inTauri()) {
    return MOCK_DRIVES.map((d) => ({ ...d, tooSmall: d.sizeBytes < minBytes }));
  }
  return invoke<UsbDrive[]>("list_drives", { minBytes, dryRun });
}

export async function loadHost(): Promise<HostInfo> {
  if (!inTauri()) {
    return { os: "preview", arch: "x86_64", canBuild: false, repoRoot: null };
  }
  return invoke<HostInfo>("host_info");
}

export async function startMake(request: MakeRequest): Promise<void> {
  if (!inTauri()) {
    mockMake(request);
    return;
  }
  await invoke("start_make", { request });
}

export async function cancelMake(): Promise<void> {
  if (!inTauri()) {
    mockCancelled = true;
    return;
  }
  await invoke("cancel_make");
}

type ProgressHandler = (event: ProgressEvent) => void;
const mockListeners = new Set<ProgressHandler>();
let mockCancelled = false;

export async function onProgress(handler: ProgressHandler): Promise<UnlistenFn> {
  if (!inTauri()) {
    mockListeners.add(handler);
    return () => {
      mockListeners.delete(handler);
    };
  }
  return listen<ProgressEvent>("make-progress", (event) => handler(event.payload));
}

function emitMock(event: ProgressEvent) {
  const safe: ProgressEvent = {
    ...event,
    log: event.log ? redactSecrets(event.log, []) : event.log,
    message: redactSecrets(event.message, []),
  };
  for (const listener of mockListeners) listener(safe);
}

async function mockMake(request: MakeRequest) {
  mockCancelled = false;
  const secret = request.wifi.password;
  const stages: Array<[string, number, string]> = [
    ["validate", 10, "Checking the selected drive"],
    ["image", 25, "Simulating image lookup"],
    ["provision", 50, "Writing Wi-Fi and hardware settings"],
    ["write", 80, "Simulating the raw write"],
    ["verify", 95, "Simulating read-back verification"],
  ];
  for (const [stage, percent, message] of stages) {
    if (mockCancelled) {
      emitMock({
        stage: "error",
        percent: 0,
        message: "Cancelled.",
        log: "Cancelled.",
        done: true,
        error: "Cancelled.",
      });
      return;
    }
    emitMock({
      stage,
      percent,
      message,
      log: redactSecrets(
        `dry-run ${stage} ssid=${request.wifi.ssid} password=${secret} drive=${request.driveId}`,
        secret ? [secret] : [],
      ),
      done: false,
    });
    await new Promise((r) => setTimeout(r, 120));
  }
  emitMock({
    stage: "done",
    percent: 100,
    message: `Dry run finished. ${request.driveId} was not erased.`,
    log: "simulation complete",
    done: true,
  });
}

export { minStickBytes };
