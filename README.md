# llm-stick

A USB stick that boots a laptop straight into a local LLM inference server.

Plug it in, pick it in the firmware's boot menu, and a few minutes later the machine serves an
OpenAI-compatible API and a chat page on port 8080, at an address it got by DHCP. Nothing is
installed and the laptop's disk is not touched. The whole system runs from RAM and the stick is
only ever mounted read-only.

The default build carries [Qwen4-35B-A3B](https://huggingface.co/Qwen/Qwen4-35B-A3B) and runs it
on the CPU with [llama.cpp](https://github.com/ggml-org/llama.cpp). The same scripts build a stick
for any other GGUF model.

![Screen of a machine booted from the stick](docs/status-screen.png)

## What you need

**The machine that boots the stick**

- x86-64 with UEFI firmware. There is no legacy BIOS boot.
- Wired Ethernet with a DHCP server on the network: a built-in port, or a USB Ethernet adapter.
  Wi-Fi is not supported.
- Enough RAM for the model: 32 GB for the default build, 16 GB for the small one
  ([which build for which machine](#which-build-for-which-machine)).
- A USB 3 port. USB 2 works but the model then takes many minutes to load.

**The stick**

- 64 GB for the default build (the image is 37 GB), 32 GB for the 16 GB build (24 GB).

**The machine that builds the stick**

- Ubuntu on x86-64 (built and tested on 26.04). The kernel, its modules, shim and GRUB are copied
  from this machine, so they are Canonical's signed ones.
- Packages:

  ```sh
  sudo apt install shim-signed grub-efi-amd64-signed busybox-static kmod mtools gdisk e2fsprogs \
      cpio zstd python3 cmake ninja-build g++ git
  sudo apt install qemu-system-x86 ovmf        # only for stick/vm.sh
  pip install -U huggingface_hub                # the hf tool, only to download models
  ```

- `sudo`, to read the kernel image in `/boot` and to write the stick.
- Free disk space for the model twice: once in the Hugging Face cache, once in the image.

## Build, test, write

```sh
stick/build.sh                               # downloads the model, builds out/llm-stick.img
stick/vm.sh --daemon                         # boots the image in QEMU with 32 GB and 8 cores
stick/check.py http://127.0.0.1:18080        # once work/vm/serial.log says "ready"
stick/vm.sh --stop
stick/write-usb.sh out/llm-stick.img /dev/sdX
```

`build.sh` builds llama.cpp on first use, packs the initramfs and writes the image.
`vm.sh` attaches the image as a read-only USB drive behind UEFI firmware, with one Ethernet card
and a DHCP server, and forwards the guest's port 8080 to `127.0.0.1:18080`. It can also boot a
written stick (`--img /dev/sdX`), other network cards (`--nic`), less RAM (`--mem 16G`) and
firmware that enforces Secure Boot (`--secure-boot`). Each script prints its options with `--help`.

`write-usb.sh` erases the drive. It refuses anything that is not a whole USB disk, asks for the
device name before writing, and reads the whole image back from the drive afterwards.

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
   server is.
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
reboots. To switch off, hold the power button: nothing is ever written to the stick.

## Which build for which machine

| Machine RAM | Weights held in RAM | Image | Context |
|---|---|---|---|
| 32 GB | UD-Q4_K_XL, 24.7 GB | 37 GB | 32,768 tokens |
| 16 GB | UD-IQ2_XXS, 11.9 GB | 24 GB | 16,384 tokens |

```sh
# 32 GB
stick/build.sh

# 16 GB
stick/build.sh --quant UD-IQ2_XXS --out out/llm-stick-16g.img --set MTP=0 \
    --set 'EXTRA_ARGS=--min-p 0.01 --presence-penalty 1.5'
```

Both are quantizations of the same model from
[unsloth/Qwen4-35B-A3B-GGUF](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF). Each comes as two
files: the weights, which are held in RAM, and an 11.5 GB n-gram table, which stays on the stick
and is read row by row. **The stick has to stay plugged in while the server runs.**

The 16 GB build also ran in a guest with 14 GB, for laptops whose graphics reserve part of the
RAM. The stick then picks a context of 8,192 tokens.

The 2-bit build gives up some quality. [Unsloth's measurements](https://unsloth.ai/docs/models/qwen4)
put its agreement with the unquantized model's top token at 84.0%, against 93.2% for UD-Q4_K_XL.
They also advise `min_p=0.01` and `presence_penalty=1.5` for their smallest quants, which
sometimes loop; that is what the `EXTRA_ARGS` above presets.

The 2-bit build is smaller, not faster. With the settings each build uses, a generated token cost
0.55 to 0.65 s of CPU time with UD-IQ2_XXS and 0.47 to 0.58 s with UD-Q4_K_XL (one thread of a
Xeon W-10885M).

## Other models

```sh
# another quantization of the default model
stick/build.sh --quant UD-IQ4_XS --out out/qwen4-iq4xs.img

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

What to check for a new model:

1. **It fits.** At boot the stick compares the size of the weights with the machine's RAM. With
   6 GiB or more to spare it gives the server a context of 32,768 tokens, from 3.5 GiB 16,384,
   below that 8,192, and under 2.5 GiB it warns that memory will run out. `CTX` in `llm.conf`
   overrides the choice.
2. **llama.cpp knows the architecture.** `LLAMA_TAG` in `stick/build.sh` pins the llama.cpp
   version. For a newer model raise it and delete `work/llama-build`.
3. **Its recommended sampling settings.** Preset them as server defaults with
   `--set 'EXTRA_ARGS=...'`; a request can still override them.
4. **It boots with the RAM of the target machine**: `stick/vm.sh --img out/my-model.img --mem 16G`,
   then `stick/check.py`.

When a model has a multi-token-prediction head, as Qwen4 does, the stick uses it to draft one token
ahead (`MTP` in `llm.conf`). Whether that pays depends on the quantization: on UD-Q4_K_XL it cut the
CPU time per generated token by about 18%, on UD-IQ2_XXS it added 19%, which is why the 16 GB build
switches it off.

Not tried: vision projectors, embedding models, anything with a GPU.

## Settings

`llm.conf` is on the stick's first partition, which is FAT and can be edited on any OS. It is read
once at boot.

| Key | Default | |
|---|---|---|
| `CTX` | by spare RAM, see above | context window in tokens |
| `THREADS` | one per physical core | |
| `PORT` | `8080` | |
| `PARALLEL` | `1` | requests served at the same time; they share the CPU and the context |
| `MTP` | `1` when the model has the head | tokens drafted ahead, `0` to switch it off |
| `API_KEY` | none | when set, clients must send `Authorization: Bearer <key>` |
| `MODEL` | first part of a split model, else the largest `.gguf` | file on the second partition |
| `EXTRA_ARGS` | none | more `llama-server` arguments; the model partition is at `/models` |

`stick/build.sh --set KEY=VALUE` presets a key on an image.

## How it works

```
UEFI firmware
 └─ shim, GRUB        Canonical's signed binaries, so Secure Boot can stay on
     └─ Ubuntu kernel + initramfs        the whole system: 111 MiB in RAM
         ├─ /etc/rc           loads drivers for the hardware it finds
         ├─ sbin/llm-net      DHCP on every wired Ethernet interface, also ones plugged in later
         ├─ sbin/llm-serve    finds the model, runs llama-server, restarts it if it stops
         └─ sbin/llm-status   the screen
```

The image has two partitions: `LLMBOOT` (FAT32, 300 MiB: shim, GRUB, kernel, initramfs, `llm.conf`)
and `LLMDATA` (ext4, the GGUF files).

The initramfs holds busybox, kmod, llama.cpp and the kernel modules for wired network cards, USB
and other storage, keyboards and laptop platform drivers, with the firmware files those ask for.
There are no GPU or Wi-Fi drivers; the screen stays on the firmware's framebuffer.

llama.cpp is built once for every x86-64 instruction-set level, from the baseline to AVX-512, and
picks the best one the CPU has when the server starts. The weights are read from the stick
straight into the server's memory with direct I/O, so RAM never holds them twice.

```
stick/build.sh        builds the image
stick/vm.sh           boots an image or a written stick in QEMU
stick/write-usb.sh    writes an image to a USB drive and reads it back
stick/check.py        tests a running server over the network and reports its speed
stick/llm.conf        default settings
stick/rootfs/         the files of the initramfs that are not copied from the build machine
```

## What has been measured

| | |
|---|---|
| Generation on a 32 GB laptop, UD-Q4_K_XL | 11.0 tokens/s over 128 tokens (CPU model not recorded) |
| Server memory, UD-Q4_K_XL, 32 GB guest | 24.4 GiB after loading, 25.1 GiB after a 6,784-token prompt; 5.8 GiB left |
| Server memory, UD-IQ2_XXS, 16 GB guest | 11.2 GiB after loading, 11.7 GiB after a 3,282-token prompt; 3.6 GiB left |
| Server memory, UD-IQ2_XXS, 14 GB guest | 11.0 GiB after loading, 11.5 GiB after the same prompt; 1.8 GiB left |
| Server memory, gemma-4-26B-A4B UD-Q4_K_XL, 24 GB guest | 16.9 GiB after loading, 17.4 GiB after a 3,396-token prompt; 5.5 GiB left |
| Power-on to ready, UD-Q4_K_XL from a stick that reads 125 MB/s | 220 s |
| Writing the 37 GB image to that stick (Kingston DataTraveler 70) | 1 hour, at 10 MB/s |

Tested so far: QEMU/KVM guests with 14 to 32 GB, and one 32 GB laptop with the default build. The
16 GB build has not run on a real machine yet. In QEMU these network cards got a DHCP lease:
e1000e, e1000, igb, virtio-net, vmxnet3, rtl8139 and a USB CDC Ethernet adapter. Secure Boot was
tested in QEMU with OVMF and Microsoft's keys enrolled.

To measure a machine, run `stick/check.py http://<address>:8080` from another one.

## Limits

- **The server is open to the network.** There is no TLS, and no API key unless `API_KEY` is set.
  Use it on a network you trust.
- **Whoever is at the keyboard is root.** The console shell has no password. The system is in RAM
  and the stick is read-only, so nothing persists.
- **CPU only.** A GPU in the machine is not used.
- **Wired Ethernet only.**
- **Secure Boot** works where the firmware trusts Microsoft's third-party UEFI certificate, which
  signs shim. Where it does not, enable that certificate in the firmware setup or turn Secure Boot
  off.

## Troubleshooting

| What you see | What to do |
|---|---|
| The browser cannot open the page | Use `http://`, not `https://` |
| `Address   none yet` | Check the cable. Wi-Fi is not supported; try a USB Ethernet adapter |
| `State   FAILED: ...` or the server keeps restarting | Alt+F2 and Enter, then `cat /run/log/events` and `tail /run/log/server.log` |
| It runs out of memory | Build a smaller quantization, or set a smaller `CTX` |
| The stick is not in the boot menu | Enable USB boot in the firmware setup; see Secure Boot above |
| Loading takes very long | Use a USB 3 port |

## Licence

The scripts in this repository are under the [MIT licence](LICENSE).

An image they build also contains software copied from the build machine (Ubuntu's kernel, modules
and firmware files, busybox, kmod, glibc, shim, GRUB), llama.cpp built from source, and the model.
If you pass an image on, the licences of those apply to it.
