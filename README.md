# llm-stick

A USB stick that boots a laptop straight into a local LLM inference server.

Plug it in, pick it in the firmware's boot menu, and a few minutes later the machine serves an
OpenAI-compatible API and a chat page on port 8080, at an address it got by DHCP. Nothing is
installed and the laptop's disk is not touched. The whole system runs from RAM, and the stick is
not written to unless you build it to [remember Wi-Fi networks](#wi-fi).

The default build carries [Qwen4-35B-A3B](https://huggingface.co/Qwen/Qwen4-35B-A3B) in two sizes,
loads the one that fits the machine it is plugged into, and runs it on the CPU with
[llama.cpp](https://github.com/ggml-org/llama.cpp). The same scripts build a stick for any other
GGUF models.

![Screen of a machine booted from the stick](docs/status-screen.png)

## What you need

**The machine that boots the stick**

- x86-64 with UEFI firmware. There is no legacy BIOS boot.
- A network with a DHCP server: wired Ethernet (a built-in port or a USB adapter), or
  [Wi-Fi](#wi-fi), which has not run on a real card yet.
- 16 GB of RAM or more for the default build
  ([which model a machine gets](#which-model-a-machine-gets)).
- A USB 3 port. USB 2 works but the model then takes many minutes to load.

**The stick**

- 64 GB for the default build (the image is 49 GB). A build with one model can be smaller.

**The machine that builds the stick**

- Ubuntu on x86-64 (built and tested on 26.04). The kernel, its modules, shim and GRUB are copied
  from this machine, so they are Canonical's signed ones.
- Packages:

  ```sh
  sudo apt install shim-signed grub-efi-amd64-signed busybox-static kmod mtools gdisk e2fsprogs \
      cpio zstd wpasupplicant iw python3 cmake ninja-build g++ git
  sudo apt install qemu-system-x86 ovmf        # only for stick/vm.sh
  pip install -U huggingface_hub                # the hf tool, only to download models
  ```

- `sudo`, to read the kernel image in `/boot` and to write the stick.
- Free disk space for the models twice: once in the Hugging Face cache, once in the image.

## Build, test, write

```sh
stick/build.sh                               # downloads the models, builds out/llm-stick.img
stick/vm.sh --daemon                         # boots the image in QEMU with 32 GB and 8 cores
stick/check.py http://127.0.0.1:18080        # once work/vm/serial.log says "ready"
stick/vm.sh --stop
stick/write-usb.sh out/llm-stick.img /dev/sdX
```

A desktop GUI for the same flow lives in [`gui/`](gui/README.md): pick the target machine's
RAM, optionally enter Wi-Fi, choose a detected USB stick, and write it. Dry-run mode walks
the wizard without erasing a drive.

To try the whole pipeline in a couple of minutes without downloading 49 GB of weights, build with the 1 MB toy model first (`stick/build.sh --repo ggml-org/models --include 'tinyllamas/stories260K.gguf' --out out/tiny.img`, then `stick/vm.sh --img out/tiny.img --mem 4G`).

`build.sh` builds llama.cpp on first use, packs the initramfs and writes the image.
`vm.sh` attaches the image as a read-only USB drive behind UEFI firmware, with one Ethernet card
and a DHCP server, and forwards the guest's port 8080 to `127.0.0.1:18080`. It can also boot a
written stick (`--img /dev/sdX`), other network cards (`--nic`), less RAM (`--mem 16G`) and
firmware that enforces Secure Boot (`--secure-boot`). With `--writable` the guest can write to the
image as it could to a stick; the image file stays as it is. Each script prints its options with
`--help`.

`write-usb.sh` erases the drive. It refuses anything that is not a whole USB disk, or that
another program is writing to, asks for the device name before writing, and reads the whole
image back from the drive afterwards.

To change only the scripts, the kernel or llama.cpp on a stick that is already written, rebuild
the boot partition and copy just that. The model is left alone:

```sh
stick/build.sh --boot-only        # prints the dd command for the stick
sudo dd if=out/llm-stick.img of=/dev/sdX bs=1M skip=1 seek=1 count=300 conv=fsync
```

This puts the image's `llm.conf` on the stick, in place of one that was edited there.

## Use it

1. Plug the stick in, connect the Ethernet cable, and start the machine from the stick. The boot
   menu is on F12, F9 or Esc on most laptops.
2. The screen shows what the stick is doing. When `State` says `ready`, `Address` is where the
   server is. Without a cable, W on the keyboard picks a [Wi-Fi](#wi-fi) network.
3. From any machine on the same network:

   ```sh
   curl http://<address>:8080/health

   curl http://<address>:8080/v1/chat/completions -H 'Content-Type: application/json' -d '{
     "messages": [{"role": "user", "content": "What is the capital of France?"}],
     "reasoning_effort": "off"
   }'

   stick/check.py http://<address>:8080       # health, model list, chat, streaming, speed
   ```

   The chat page is at `http://<address>:8080/`. OpenAI clients take `http://<address>:8080/v1`
   as the base URL. The `model` field can be left out.

Qwen4 thinks before it answers unless the request says `"reasoning_effort": "off"`.

The address is `http://`, not `https://`: the server has no TLS, and a browser that tries
`https://` just waits.

On the machine itself, Alt+F2 and then Enter give a root shell; the logs are in `/run/log/`. A
serial port, when there is one, gets the event lines and a shell at 115200 baud. Ctrl+Alt+Del
reboots. To switch off, hold the power button.

## Wi-Fi

W on the stick's screen, or `llm-wifi` in a shell on it, lists the networks in range:

```
 llm-stick: Wi-Fi

 This machine is in no Wi-Fi network.
 Networks it joins are forgotten when it is switched off.

   1  Test Net                          ####  passphrase
   2  Open Guest                        ####  open

 1-9: join.  R: look again.  H: a network that hides its name.  Q: back.
```

A digit joins that network, after asking for its passphrase when it has one. The passphrase is
shown while you type: the console reads every keyboard as a US one, so on another layout some
symbols sit on other keys. The address then comes up on the main screen as a wired one does. With
a cable plugged in too, the server answers at both addresses.

It joins WPA2 and WPA3 networks with a passphrase, and open ones. It does not do company or
campus logins (802.1X), WEP, or networks that want a web page filled in first. A guest network
that keeps its clients apart also keeps them from reaching the server.

**A network known in advance.** `WIFI_SSID` and `WIFI_PSK` in [`llm.conf`](#settings) name a
network that the stick joins at boot with nobody at its keyboard. The GUI writes these when you
enter Wi-Fi there. The passphrase is plain text on the boot partition.

**Remembering networks.** By default nothing is written to the stick, and the network has to be
picked again after every boot. A stick built with

```sh
stick/build.sh --remember-wifi
```

gets a third partition of 16 MiB, `LLMSAVE`. The networks joined on the screen are saved there and
joined again at the next boot; `L` in the selector leaves one and forgets it. **Their passphrases
are stored as plain text: whoever holds the stick can read them.** The GUI has the same choice in
its Network step. A stick that is already written gets the partition without being written again:

```sh
sudo sgdisk -n 3:0:+16M -c 3:LLMSAVE /dev/sdX
sudo partprobe /dev/sdX
sudo mke2fs -t ext4 -L LLMSAVE /dev/sdX3
```

**What is tested.** The selector, WPA2, WPA3, open and hidden networks, a network named in
`llm.conf`, and the remembering, in a VM against the kernel's simulated radios
(`mac80211_hwsim`). **No real Wi-Fi card has been tried yet.** The stick carries the kernel's own
Wi-Fi drivers with the firmware files Ubuntu ships for them. A card that needs a driver from
outside the kernel will not work.

To try it in a VM, which has no Wi-Fi card, make a simulated one in the guest:

```sh
stick/vm.sh --writable      # this terminal becomes a root shell on the stick
llm-wifi-sim                # a simulated card, and a network "Test Net", passphrase "correct horse"
llm-wifi                    # the selector, as W shows it on the screen
```

## Which model a machine gets

The default build puts two quantizations of the model on the stick, both from
[unsloth/Qwen4-35B-A3B-GGUF](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF):

| | Weights held in RAM | For machines with |
|---|---|---|
| UD-Q4_K_XL (4-bit) | 24.7 GB | 32 GB or more |
| UD-IQ2_XXS (2-bit) | 11.9 GB | 16 or 24 GB |

At boot the stick loads the largest model that still gets a context of 32,768 tokens in the
machine's free memory (or of `CTX` tokens, when `llm.conf` sets that), and the smallest one when
none does. The `Model` line on the screen names the ones it passed over. `MODEL` in `llm.conf`
names the file to load outright.

Measured with the default image in QEMU guests, after loading and 13 short requests:

| Guest RAM | Model loaded | Context | Server memory | RAM left |
|---|---|---|---|---|
| 32 GB | UD-Q4_K_XL | 186,368 | 28.5 GiB | 2.2 GiB |
| 24 GB | UD-IQ2_XXS | 407,552 | 20.7 GiB | 2.1 GiB |
| 16 GB | UD-IQ2_XXS | 80,896 | 12.9 GiB | 2.1 GiB |
| 14 GB | UD-IQ2_XXS | 8,192 | 11.2 GiB | 1.9 GiB |

The 14 GB row stands for a laptop whose graphics reserve 2 GB of its 16: the 2-bit weights then
leave room for the minimum context only.

Each quantization comes as two files: the weights, which are held in RAM, and an 11.5 GB n-gram
table, which stays on the stick and is read row by row. The table is the same file for both, and
the image holds it once. **The stick has to stay plugged in while the server runs.**

The 2-bit model gives up some quality. [Unsloth's measurements](https://unsloth.ai/docs/models/qwen4)
put its agreement with the unquantized model's top token at 84.0%, against 93.2% for UD-Q4_K_XL.
They also advise `min_p=0.01` and `presence_penalty=1.5` for their smallest quants, which
sometimes loop; `llm.conf` sets those for it.

The 2-bit model is smaller, not faster. With the settings each one gets, a generated token cost
0.55 to 0.65 s of CPU time with UD-IQ2_XXS and 0.47 to 0.58 s with UD-Q4_K_XL (one thread of a
Xeon W-10885M).

A stick with one of them only:

```sh
stick/build.sh --quant UD-Q4_K_XL --out out/llm-stick-32g.img     # 37 GB image
stick/build.sh --quant UD-IQ2_XXS --out out/llm-stick-16g.img     # 24 GB image
```

More `--quant` options put more sizes on one stick, for the machines in between.

## Context

The stick gives the server as much context as the machine's memory allows. Before it loads the
weights it has llama.cpp work out, in a dry run, what a token of context costs for this model
(25 KiB for Qwen4), and sizes the context so that about 2 GiB of RAM stay free. It never goes
below 8,192 tokens or above what the model was trained with. `CTX` in `llm.conf` overrides it.
The table above shows what that gives. The free RAM is there for what the server allocates as it
works: over the 13 requests its memory grew by 0.1 to 0.2 GiB.

A CPU reads a long prompt slowly, so a full context is something a conversation grows into. In
the 16 GB guest a 21,882-token prompt took 20 minutes to read (18 tokens/s, on a busy host), and
the model then answered a question about its first sentence. The follow-up in the same
conversation took 3 seconds: the server keeps what it has read and only processes what is new.

## Other models

```sh
# files from another Hugging Face repository
stick/build.sh --repo unsloth/gemma-4-26B-A4B-it-GGUF \
    --include 'gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf' --out out/gemma4.img

# a 1 MB toy model, to try the whole pipeline in a minute
stick/build.sh --repo ggml-org/models --include 'tinyllamas/stories260K.gguf' --out out/tiny.img

# GGUF files you already have; for a split model, every part
stick/build.sh --out out/my-model.img ~/models/my-model.gguf
```

The gemma-4 and the toy image have been booted in a VM. gemma-4 is a 17 GB file and needs a machine
with 24 GB.

Several `--include` options, or several files, put several models on one stick. The stick then
chooses among them [as above](#which-model-a-machine-gets): the largest that fits the machine.

What to check for a new model:

1. **It fits.** The weights have to leave room for a context ([above](#context)). When even
   8,192 tokens leave less than about 1 GiB free, the screen warns that memory will run out.
2. **llama.cpp knows the architecture.** `LLAMA_TAG` in `stick/build.sh` pins the llama.cpp
   version. For a newer model raise it and delete `work/llama-build`.
3. **Its recommended sampling settings.** Make them the server's defaults in a section of
   `stick/llm.conf` ([Settings](#settings)) before building; a request can still override them.
4. **It boots with the RAM of the target machine**: `stick/vm.sh --img out/my-model.img --mem 16G`,
   then `stick/check.py`.

When a model has a multi-token-prediction head, as Qwen4 does, the stick uses it to draft one token
ahead (`MTP` in `llm.conf`). Whether that pays depends on the quantization: on UD-Q4_K_XL it cut the
CPU time per generated token by about 18%, on UD-IQ2_XXS it added 19%, which is why `llm.conf`
switches it off for that one.

Not tried: vision projectors, embedding models, anything with a GPU.

## Settings

`llm.conf` is on the stick's first partition, which is FAT and can be edited on any OS. It is read
once at boot.

| Key | Default | |
|---|---|---|
| `CTX` | as large as the RAM allows, see [Context](#context) | context window in tokens |
| `THREADS` | one per physical core | |
| `PORT` | `8080` | |
| `PARALLEL` | `1` | requests served at the same time; they share the CPU and the context |
| `MTP` | `1` when the model has the head | tokens drafted ahead, `0` to switch it off |
| `API_KEY` | none | when set, clients must send `Authorization: Bearer <key>` |
| `MODEL` | the largest that fits, see [above](#which-model-a-machine-gets) | file on the second partition to load |
| `EXTRA_ARGS` | none | more `llama-server` arguments; the model partition is at `/models` |
| `WIFI_SSID` | none | a [Wi-Fi](#wi-fi) network to join at boot |
| `WIFI_PSK` | none | its passphrase; leave it out for an open network. Never shown on the screen |
| `WIFI_COUNTRY` | none | two-letter code of the country the machine is in, for example `US` |

A line with a model's name in brackets starts settings for that model only. `*` stands for any
text, and `[*]` goes back to all models. The default file uses this for the 2-bit quantization:

```
[Qwen4-35B-A3B-UD-IQ2_XXS]
EXTRA_ARGS=--min-p 0.01 --presence-penalty 1.5
MTP=0
```

`stick/build.sh --set KEY=VALUE` presets a key for all models on an image.

## Hardware compatibility

| Component | Support | Notes |
|---|---|---|
| CPU | x86-64 (SSE4.2 through AVX2, AVX-512, AVX-VNNI) | One llama.cpp build ships all CPU variants and picks the best ISA at start |
| Firmware | UEFI (x86-64), Secure Boot on or off | Uses Canonical's signed shim + GRUB; no legacy BIOS boot |
| Network | Wired Ethernet, USB Ethernet adapters, and [Wi-Fi](#wi-fi) | Hot-plugged adapters get DHCP automatically. Wi-Fi has run only against simulated radios |
| GPU | Not used | CPU-only inference; display stays on the firmware framebuffer |
| RAM | 16 GB+ for the default image (less for smaller GGUFs) | Integrated graphics may reserve ~2 GB from nominal RAM |
| Storage | USB 3 stick (64 GB for default image) | Read-only unless built with `--remember-wifi`; internal disks are never touched |

## How it works

```
UEFI firmware
 └─ shim, GRUB        Canonical's signed binaries, so Secure Boot can stay on
     └─ Ubuntu kernel + initramfs        the whole system: 213 MiB in RAM
         ├─ /etc/rc           loads drivers for the hardware it finds
         ├─ sbin/llm-net      DHCP on every Ethernet and Wi-Fi interface, also ones plugged in
         │                    later; wpa_supplicant on the Wi-Fi ones
         ├─ sbin/llm-serve    picks the model, sizes the context, runs llama-server and
         │                    restarts it if it stops
         ├─ sbin/llm-status   the screen
         └─ sbin/llm-wifi     the Wi-Fi selector
```

The image has two partitions: `LLMBOOT` (FAT32, 300 MiB: shim, GRUB, kernel, initramfs, `llm.conf`)
and `LLMDATA` (ext4, the GGUF files). `--remember-wifi` adds `LLMSAVE` (ext4, 16 MiB), the only
one the stick ever writes to.

The initramfs holds busybox, kmod, llama.cpp, wpa_supplicant and the kernel modules for wired and
Wi-Fi network cards, USB and other storage, keyboards and laptop platform drivers, with the
firmware files those ask for. There are no GPU drivers; the screen stays on the firmware's
framebuffer.

llama.cpp is built once for every x86-64 instruction-set level, from the baseline to AVX-512, and
picks the best one the CPU has when the server starts. The weights are read from the stick
straight into the server's memory with direct I/O, so RAM never holds them twice.

```
stick/build.sh        builds the image
stick/vm.sh           boots an image or a written stick in QEMU
stick/write-usb.sh    writes an image to a USB drive and reads it back
stick/check.py        tests a running server over the network and reports its speed
stick/test.py         unit tests for the scripts; no root, QEMU, or model download
stick/llm.conf        default settings
stick/rootfs/         the files of the initramfs that are not copied from the build machine
```

## What has been measured

| | |
|---|---|
| Generation on a 32 GB laptop, UD-Q4_K_XL | 11.0 tokens/s over 128 tokens (CPU model not recorded) |
| Context the stick picked on that laptop | 144,384 tokens, before Wi-Fi support; that costs about 4,000 |
| Power-on to ready, UD-Q4_K_XL from a stick that reads 125 MB/s | 220 s |
| Writing a 37 GB image to that stick (Kingston DataTraveler 70) | 1 hour, at 10 MB/s |

Tested so far: QEMU/KVM guests with 14 to 32 GB, and one 32 GB laptop with a stick that held the
4-bit model only. The 2-bit model and the choice between the two have run only in VMs. In QEMU
these network cards got a DHCP lease: e1000e, e1000, igb, virtio-net, vmxnet3, rtl8139 and a USB
CDC Ethernet adapter. Wi-Fi has run only in QEMU, against simulated radios. Secure Boot was tested
in QEMU with OVMF and Microsoft's keys enrolled.

To measure a machine, run `stick/check.py http://<address>:8080` from another one.

## Limits

- **The server is open to the network.** There is no TLS, and no API key unless `API_KEY` is set.
  Use it on a network you trust.
- **Whoever is at the keyboard is root**, and can put the machine into another Wi-Fi network. The
  console shell has no password. The system is in RAM, so nothing persists but the Wi-Fi networks
  on a stick built to remember them.
- **CPU only.** A GPU in the machine is not used.
- **Wi-Fi has only run against simulated radios**, see [Wi-Fi](#wi-fi). Wired Ethernet is the
  tested way.
- **Secure Boot** works where the firmware trusts Microsoft's third-party UEFI certificate, which
  signs shim. Where it does not, enable that certificate in the firmware setup or turn Secure Boot
  off.

## Troubleshooting

| What you see | What to do |
|---|---|
| The browser cannot open the page | Use `http://`, not `https://` |
| `Address   none yet` | Check the cable, or press W for Wi-Fi |
| W finds no Wi-Fi card | The stick has no driver or firmware for it: Alt+F2 and Enter, then `dmesg \| grep -i -e firmware -e wlan`. Use a cable or a USB Ethernet adapter |
| A Wi-Fi network is not joined | Check the passphrase as it appears on the screen; `cat /run/log/wifi.log` has the reason |
| `State   FAILED: ...` or the server keeps restarting | Alt+F2 and Enter, then `cat /run/log/events` and `tail /run/log/server.log` |
| It runs out of memory | Build a smaller quantization, or set a smaller `CTX` |
| It loaded a smaller model than expected | `cat /run/log/events` on the Alt+F2 shell says how much memory was free and what it passed over; `MODEL` in `llm.conf` forces one |
| The stick is not in the boot menu | Enable USB boot in the firmware setup; see Secure Boot above |
| Loading takes very long | Use a USB 3 port |
| A 16 GB laptop gets an 8,192-token context | Integrated graphics often reserve about 2 GB of RAM, leaving about 14 GB. Override `CTX` in `llm.conf`, or build a stick with a smaller model |
| Editing `llm.conf` from Windows or macOS | Mount the `LLMBOOT` FAT32 partition and edit `llm.conf` directly. CRLF line endings and a missing trailing newline are handled |
| Checking the scripts without a stick | `python3 stick/test.py` checks shell syntax, `llm.conf` parsing, model sizing, CLI flags, and `check.py` against a local mock server |

## Licence

The scripts in this repository are under the [MIT licence](LICENSE).

An image they build also contains software copied from the build machine (Ubuntu's kernel, modules
and firmware files, busybox, kmod, glibc, shim, GRUB), llama.cpp built from source, and the model.
If you pass an image on, the licences of those apply to it.
