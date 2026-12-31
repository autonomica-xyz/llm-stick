# llm-stick desktop GUI

A Tauri v2 desktop app (macOS, Linux, Windows) for choosing a hardware profile, optionally
provisioning Wi-Fi, picking a removable USB stick, and writing an `llm-stick` image.

The GUI follows the repository's real profiles:

| Profile | Target RAM | Models | Stick |
|---|---|---|---|
| 16 GB laptop | 16 GB | Qwen4 UD-IQ2_XXS | 32 GB |
| 24 GB machine | 24 GB | Qwen4 UD-IQ2_XXS | 32 GB |
| 32 GB or more (default) | 32 GB+ | both Qwen4 quants | 64 GB |
| 32 GB, 4-bit only | 32 GB+ | Qwen4 UD-Q4_K_XL | 64 GB |
| 24 GB, Gemma 4 | 24 GB | gemma-4-26B-A4B-it | 32 GB |
| Toy model | 4 GB | stories260K | 2 GB |

Inference is CPU-only. The GPU is not used. The boot machine still needs x86-64 UEFI.

## Architecture

- **Frontend:** React + TypeScript + Vite. Wizard steps: Hardware → Network → USB stick → Make.
- **Backend:** Rust. USB enumeration, country detection, `llm.conf` provisioning, image build
  on Ubuntu, raw write, verification, cancel, and dry-run simulation.
- **Why Tauri:** native installers, a small runtime, and OS webviews (WebKitGTK, WKWebView,
  WebView2) without bundling Chromium.

Wi-Fi credentials are written to `llm.conf` as `WIFI_SSID`, `WIFI_PSK`, and `WIFI_COUNTRY`.
Logs and progress events redact the password. Dry-run mode lists simulated USB sticks and
never opens a block device.

**Remember Wi-Fi networks joined on the stick**, in the Network step, gives the stick the
partition of `stick/build.sh --remember-wifi`: networks picked on the stick's own screen are
saved there, their passwords as plain text, and joined again at the next boot. Without it the
stick is never written to. An image that was built the other way gets the partition added or
removed before it is written, on a machine with `sgdisk` and `mke2fs`; elsewhere the app says
which kind of image it needs.

Building a stick image still needs Ubuntu, because `stick/build.sh` copies that machine's
signed kernel, shim, and GRUB. On macOS and Windows the GUI writes a prepared image.

## Develop

Linux packages (Debian/Ubuntu):

```sh
sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev \
    libssl-dev libayatana-appindicator3-dev librsvg2-dev
```

Then:

```sh
cd gui
npm install
npm run tauri dev
```

The frontend can also be opened in a browser (`npm run dev`) with mocked USB drives, for UI
work without the native shell.

## Test

```sh
cd gui
npm run lint
npm run typecheck
npm test
cd src-tauri && cargo test
```

Rust tests cover hardware-profile mapping, country auto-detection, USB parsers with macOS /
Linux / Windows fixtures, Wi-Fi config generation, and password redaction.

## Package

```sh
cd gui
npm run tauri build
```

Installers land in `gui/src-tauri/target/release/bundle/`:

- Linux: `.deb` and `.AppImage`
- macOS: `.app` and `.dmg`
- Windows: `.msi` and `.exe` NSIS installer

Run lint, typecheck, unit tests, and desktop builds locally on Ubuntu, macOS, and Windows.
