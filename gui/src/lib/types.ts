export type HardwareProfile = {
  id: string;
  title: string;
  summary: string;
  ramGb: number;
  minStickGb: number;
  imageGbApprox: number;
  cpu: string;
  gpu: string;
  firmware: string;
  network: string;
  repo: string | null;
  quants: string[];
  includes: string[];
  modelFiles: string[];
  recommendedModel: string;
  notes: string;
};

export type CountryInfo = { code: string; name: string };

export type DetectedCountry = {
  code: string;
  source: string;
  countries: CountryInfo[];
};

export type UsbDrive = {
  id: string;
  path: string;
  vendor: string;
  model: string;
  sizeBytes: number;
  sizeLabel: string;
  removable: boolean;
  transport: string;
  mountpoints: string[];
  system: boolean;
  tooSmall: boolean;
};

export type WifiConfig = {
  enabled: boolean;
  ssid: string;
  password: string;
  country: string;
};

export type MakeRequest = {
  profileId: string;
  wifi: WifiConfig;
  driveId: string;
  confirm: string;
  dryRun: boolean;
  imagePath?: string | null;
  /** A partition on the stick for the Wi-Fi networks joined on its screen. */
  rememberWifi: boolean;
};

export type ProgressEvent = {
  stage: string;
  percent: number;
  message: string;
  log?: string | null;
  done: boolean;
  error?: string | null;
};

export type HostInfo = {
  os: string;
  arch: string;
  canBuild: boolean;
  repoRoot?: string | null;
};

export const STEPS = ["Hardware", "Network", "USB stick", "Make"] as const;
export type Step = (typeof STEPS)[number];
