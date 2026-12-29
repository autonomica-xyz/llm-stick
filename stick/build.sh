#!/usr/bin/env bash
# Builds a USB stick image that boots straight into an OpenAI-compatible inference server.
#
#   UEFI -> shim + GRUB (signed, so Secure Boot can stay on) -> Ubuntu kernel
#        -> initramfs: DHCP on Ethernet (and Wi-Fi when llm.conf sets WIFI_SSID), llama-server on port 8080
#        -> the GGUF model, read from the second partition into RAM
#
#   stick/build.sh [options] [FILE.gguf ...]
#
# Without files the models come from Hugging Face. Several models can go on one stick: at
# boot it loads the largest one that fits the machine's memory. For a split model pass every
# part.
#
#   --repo ID       Hugging Face repository          (default unsloth/Qwen4-35B-A3B-GGUF)
#   --quant NAME    directory of a quant in it; may be repeated
#                   (default: UD-Q4_K_XL for machines with 32 GB and UD-IQ2_XXS for 16 GB)
#   --include GLOB  files to take from the repository, for one that has no directory per
#                   quant, e.g. --include 'gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf'; may be repeated
#   --kernel VER    kernel version to ship           (default: newest installed one)
#   --out FILE      image to write                   (default out/llm-stick.img)
#   --set KEY=VALUE llm.conf setting to preset on this image; may be repeated
#   --boot-only     rewrite only the boot partition of an existing image (new scripts,
#                   kernel or llama.cpp); the model partition and the image's llm.conf are
#                   kept. Prints the command that copies that partition onto a written stick.
#
# Examples:
#   stick/build.sh                                   # both quants: machines from 16 GB up
#   stick/build.sh --quant UD-Q4_K_XL --out out/llm-stick-32g.img   # one quant only
#   stick/build.sh --out out/my-model.img ~/models/my-model.gguf    # any GGUF files
#
# Build host: Ubuntu on x86-64 with the packages
#   shim-signed grub-efi-amd64-signed busybox-static kmod mtools gdisk e2fsprogs cpio zstd
#   python3 cmake ninja-build g++ git
#   wpasupplicant iw          # optional: Wi-Fi at boot when llm.conf sets WIFI_SSID
# The kernel image in /boot is readable by root only: sudo is used for that one file.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
TOP=$(dirname "$HERE")
WORK=$TOP/work
REPO=unsloth/Qwen4-35B-A3B-GGUF
INCLUDES=()
DEFAULT_INCLUDES=('UD-Q4_K_XL/*.gguf' 'UD-IQ2_XXS/*.gguf')
KVER=
IMG=$TOP/out/llm-stick.img
BOOT_ONLY=0
LLAMA_TAG=b13735        # needs b12969 or newer for Qwen4
LLAMA=$WORK/llama-build/bin
SHIM=/usr/lib/shim/shimx64.efi.dualsigned
GRUB=/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed
MOKMGR=/usr/lib/shim/mmx64.efi
CMDLINE="console=tty0 console=ttyS0,115200n8 loglevel=4 panic=30 usbcore.autosuspend=-1"

die()  { echo "error: $*" >&2; exit 1; }
info() { echo "==> $*"; }

FILES=()
SETS=()
while (( $# )); do
    case "$1" in
        --repo)   REPO=$2; shift 2 ;;
        --quant)  INCLUDES+=("$2/*.gguf"); shift 2 ;;
        --include) INCLUDES+=("$2"); shift 2 ;;
        --kernel) KVER=$2; shift 2 ;;
        --out)    IMG=$2; shift 2 ;;
        --set)
            case ${2%%=*} in
                CTX|THREADS|PORT|PARALLEL|MTP|API_KEY|MODEL|EXTRA_ARGS|WIFI_SSID|WIFI_PSK|WIFI_COUNTRY) [[ $2 == *=* ]] || die "--set needs KEY=VALUE" ;;
                *) die "--set: unknown llm.conf key '${2%%=*}'" ;;
            esac
            SETS+=("$2"); shift 2 ;;
        --boot-only) BOOT_ONLY=1; shift ;;
        -h|--help) sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"; exit 0 ;;
        -*)       die "unknown option $1" ;;
        *)        FILES+=("$1"); shift ;;
    esac
done

for t in mformat mcopy mmd sgdisk mke2fs cpio zstd depmod modinfo python3 ldd strip busybox; do
    command -v "$t" > /dev/null || die "$t is not installed"
done
for f in "$SHIM" "$GRUB" "$MOKMGR"; do
    [[ -f $f ]] || die "$f is missing (packages shim-signed and grub-efi-amd64-signed)"
done
mkdir -p "$WORK" "$(dirname "$IMG")"

# ---- kernel --------------------------------------------------------------------------
if [[ -z $KVER ]]; then
    for v in $(ls /lib/modules | sort -rV); do
        [[ -e /boot/vmlinuz-$v && -e /lib/modules/$v/modules.dep ]] && { KVER=$v; break; }
    done
fi
MODS=/lib/modules/$KVER
[[ -e /boot/vmlinuz-$KVER && -e $MODS/modules.dep ]] || die "kernel '$KVER' is not installed with its modules"
info "Kernel $KVER"
if [[ -r /boot/vmlinuz-$KVER ]]; then
    cp "/boot/vmlinuz-$KVER" "$WORK/vmlinuz"
else
    sudo cat "/boot/vmlinuz-$KVER" > "$WORK/vmlinuz"
fi

# ---- llama.cpp -----------------------------------------------------------------------
# One build for every x86-64 CPU: the CPU backend is compiled once per instruction set
# (SSE4.2 ... AVX2 ... AVX-512, AVX-VNNI) and the best one is picked when the server starts.
if [[ ! -x $LLAMA/llama-server || ! -x $LLAMA/llama-fit-params ]]; then
    info "Building llama.cpp $LLAMA_TAG"
    [[ -d $WORK/llama.cpp ]] ||
        git clone --quiet --depth 1 --branch "$LLAMA_TAG" https://github.com/ggml-org/llama.cpp "$WORK/llama.cpp"
    cmake -S "$WORK/llama.cpp" -B "$WORK/llama-build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_RPATH='$ORIGIN' -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON \
        -DGGML_BACKEND_DL=ON -DGGML_NATIVE=OFF -DGGML_CPU_ALL_VARIANTS=ON \
        -DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF > "$WORK/llama-cmake.log"
    cmake --build "$WORK/llama-build" --target llama-server llama-fit-params > "$WORK/llama-build.log"
fi

# ---- model ---------------------------------------------------------------------------
if (( BOOT_ONLY )); then
    [[ -f $IMG ]] || die "--boot-only needs an existing image: $IMG"
elif (( ${#FILES[@]} == 0 )); then
    command -v hf > /dev/null || die "no GGUF files given and the 'hf' tool is not installed"
    (( ${#INCLUDES[@]} )) || INCLUDES=("${DEFAULT_INCLUDES[@]}")
    info "Fetching ${INCLUDES[*]} from $REPO (skipped when already in the Hugging Face cache)"
    hf_args=()
    for p in "${INCLUDES[@]}"; do hf_args+=(--include "$p"); done
    snap=$(hf download "$REPO" "${hf_args[@]}" | tail -n 1)
    snap=${snap#path=}          # newer hf versions print "path=<dir>"
    for p in "${INCLUDES[@]}"; do
        # shellcheck disable=SC2206   # the pattern is expanded here, inside the snapshot
        FILES+=("$snap"/$p)
    done
fi
data_bytes=0
declare -A PLACED=()            # a file's real path -> its name in the image
(( BOOT_ONLY )) || { rm -rf "$WORK/data"; mkdir -p "$WORK/data"; }
for f in "${FILES[@]}"; do
    [[ -f $f ]] || die "model file not found: $f"
    real=$(readlink -f "$f")
    dst=$WORK/data/$(basename "$f")
    if [[ -n ${PLACED[$real]:-} ]]; then
        # The same file under a second name, as the n-gram table that the quants of Qwen4
        # share: a hard link, so the image holds it once.
        ln "${PLACED[$real]}" "$dst"
        info "Model file $(basename "$f") (the same file as $(basename "${PLACED[$real]}"), stored once)"
        continue
    fi
    ln "$real" "$dst" 2> /dev/null || cp --reflink=auto "$real" "$dst"
    PLACED[$real]=$dst
    data_bytes=$(( data_bytes + $(stat -c %s "$real") ))
    info "Model file $(basename "$f") ($(( $(stat -c %s "$real") >> 20 )) MiB)"
done

# ---- initramfs -----------------------------------------------------------------------
info "Assembling the initramfs"
R=$WORK/initramfs
rm -rf "$R"
mkdir -p "$R"/{bin,sbin,etc,proc,sys,dev,run,tmp,boot,models,opt/llama,lib/firmware} "$R/lib/modules/$KVER"
cp -a "$HERE/rootfs/." "$R/"
echo 'root:x:0:0:root:/:/bin/sh' > "$R/etc/passwd"
echo 'root:x:0:' > "$R/etc/group"

# copy_libs FILE: the system libraries FILE is linked against, at the paths the loader uses.
copy_libs() {
    local lib
    while read -r lib; do
        [[ $lib == "$LLAMA"/* || -e $R$lib ]] && continue
        install -D -m 755 "$(readlink -f "$lib")" "$R$lib"
    done < <(ldd "$1" 2> /dev/null | awk '$2 == "=>" && $3 ~ /^\// {print $3} $1 ~ /^\// {print $1}')
}

install -m 755 "$(command -v busybox)" "$R/bin/busybox"
copy_libs "$R/bin/busybox"
for a in $("$R/bin/busybox" --list); do
    case $a in busybox|modprobe|insmod|rmmod|lsmod|depmod|modinfo) ;; *) ln -s busybox "$R/bin/$a" ;; esac
done

# kmod instead of busybox modprobe: Ubuntu's modules are zstd-compressed.
install -m 755 "$(readlink -f "$(command -v kmod)")" "$R/sbin/kmod"
copy_libs "$R/sbin/kmod"
for a in modprobe insmod rmmod lsmod modinfo; do ln -s kmod "$R/sbin/$a"; done

cp -a "$LLAMA"/llama-server "$LLAMA"/llama-fit-params "$LLAMA"/lib{llama,mtmd,ggml}*.so* "$R/opt/llama/"
rm -f "$R"/opt/llama/libllama-{bench,cli}-impl.so
for f in "$R"/opt/llama/*; do
    [[ -L $f ]] && continue
    copy_libs "$LLAMA/$(basename "$f")"
    strip --strip-unneeded "$f"
done

# Drivers for what a laptop or a VM can boot this from and reach a network with, plus
# keyboards and the platform drivers that expose the performance settings. No GPU drivers:
# the screen stays on the firmware framebuffer. Dependencies are added from modules.dep.
MODULE_DIRS=(
    drivers/net/ethernet drivers/net/usb drivers/net/phy drivers/net/mdio drivers/net/pcs
    drivers/net/wireless drivers/net/vmxnet3 drivers/net/hyperv
    drivers/usb/host drivers/usb/storage drivers/usb/typec drivers/thunderbolt
    drivers/mmc drivers/misc/cardreader drivers/ata drivers/nvme/host drivers/scsi drivers/hv
    drivers/hid drivers/input/serio drivers/i2c/busses drivers/mfd
    drivers/platform drivers/acpi drivers/cpufreq drivers/thermal drivers/hwmon drivers/powercap
    fs/nls
)
python3 - "$MODS" "${MODULE_DIRS[@]}" > "$WORK/modules.list" << 'EOF'
import re, sys
mods, dirs = sys.argv[1], tuple("kernel/" + d + "/" for d in sys.argv[2:])
dep = {}
for line in open(mods + "/modules.dep"):
    name, _, rest = line.partition(":")
    dep[name] = rest.split()
by_name = {re.sub(r"\.ko.*", "", p.rsplit("/", 1)[1]).replace("-", "_"): p for p in dep}
for fn in ("modules.softdep", "modules.weakdep"):        # "softdep A pre: B C post: D"
    try:
        for line in open(mods + "/" + fn):
            w = line.split()
            if len(w) > 2 and w[0] in ("softdep", "weakdep"):
                a = by_name.get(w[1].replace("-", "_"))
                if a:
                    dep[a] += [by_name[n.replace("-", "_")] for n in w[2:]
                               if not n.endswith(":") and n.replace("-", "_") in by_name]
    except FileNotFoundError:
        pass
todo = [p for p in dep if p.startswith(dirs)]
seen = set()
while todo:
    p = todo.pop()
    if p not in seen:
        seen.add(p)
        todo += dep[p]
print("\n".join(sorted(seen)))
EOF
( cd "$MODS" && cpio -pdm --quiet "$R/lib/modules/$KVER" < "$WORK/modules.list" )
cp "$MODS"/modules.{builtin,builtin.modinfo,order} "$R/lib/modules/$KVER/"
depmod -b "$R" "$KVER"

# Firmware those drivers ask for (network chips mostly). Wired-adapter files over
# 2 MiB are left out: they belong to data-centre adapters. Wi-Fi firmware is kept
# up to 8 MiB so common laptop chips can associate.
( cd "$MODS" && xargs modinfo -F firmware < "$WORK/modules.list" ) | sort -u | while read -r fw; do
    for src in "/lib/firmware/$fw" "/lib/firmware/$fw.zst"; do
        [[ -f $src ]] || continue
        max=2097152
        [[ $fw == *iwlwifi* || $fw == *ath* || $fw == *rtw* || $fw == *brcm* || $fw == *mediatek* || $fw == *mt76* ]] && max=8388608
        (( $(stat -L -c %s "$src") <= max )) && install -D -m 644 "$src" "$R/lib/firmware/${src#/lib/firmware/}"
        break
    done
done

# Wi-Fi userspace, when the build host has it. The stick still boots without these;
# llm-net then reports that Wi-Fi was requested but the tools are missing.
for t in wpa_supplicant wpa_cli iw; do
    if command -v "$t" > /dev/null; then
        install -D -m 755 "$(readlink -f "$(command -v "$t")")" "$R/sbin/$t"
        copy_libs "$R/sbin/$t"
    fi
done

( cd "$R" && find . -print0 | LC_ALL=C sort -z | cpio --null -o -H newc -R 0:0 --quiet ) |
    zstd -q -T0 -15 > "$WORK/initrd.img"
info "initramfs: $(( $(stat -c %s "$WORK/initrd.img") >> 20 )) MiB compressed, $(du -sm "$R" | cut -f1) MiB in RAM"

# ---- boot partition (FAT32) ----------------------------------------------------------
cat > "$WORK/grub.cfg" << EOF
search --no-floppy --set=root --label LLMBOOT
linux /vmlinuz $CMDLINE
initrd /initrd.img
boot
EOF
boot_bytes=$(( $(stat -c %s "$WORK/vmlinuz") + $(stat -c %s "$WORK/initrd.img") + (8 << 20) ))
esp_mb=$(( boot_bytes * 5 / 4 / 1048576 + 32 ))
(( esp_mb >= 300 )) || esp_mb=300          # smaller volumes cannot be FAT32
ESP=$WORK/esp.img
rm -f "$ESP"
truncate -s "${esp_mb}M" "$ESP"
mformat -i "$ESP" -F -v LLMBOOT ::
mmd -i "$ESP" ::/EFI ::/EFI/BOOT ::/EFI/ubuntu
# No fbx64.efi on purpose: with it, shim would add a boot entry to the machine's NVRAM.
mcopy -i "$ESP" "$SHIM" ::/EFI/BOOT/BOOTX64.EFI
mcopy -i "$ESP" "$GRUB" ::/EFI/BOOT/grubx64.efi
mcopy -i "$ESP" "$MOKMGR" ::/EFI/BOOT/mmx64.efi
# Ubuntu's GRUB reads /EFI/ubuntu/grub.cfg, and the one next to itself if that is missing.
mcopy -i "$ESP" "$WORK/grub.cfg" ::/EFI/ubuntu/grub.cfg
mcopy -i "$ESP" "$WORK/grub.cfg" ::/EFI/BOOT/grub.cfg
rm -f "$WORK/llm.conf"
if (( BOOT_ONLY )); then
    mcopy -i "$IMG@@1M" ::/llm.conf "$WORK/llm.conf"        # the settings this image has
else
    cp "$HERE/llm.conf" "$WORK/llm.conf"
fi
if (( ${#SETS[@]} )); then
    { printf '\n# Preset when this image was built, for all models.\n[*]\n'; printf '%s\n' "${SETS[@]}"; } >> "$WORK/llm.conf"
fi
mcopy -i "$ESP" "$WORK/vmlinuz" "$WORK/initrd.img" "$WORK/llm.conf" ::/

if (( BOOT_ONLY )); then
    have=$(sgdisk -i 1 "$IMG" | awk '/^Partition size/ {print $3}')
    (( have == esp_mb * 2048 )) || die "the boot partition of $IMG is not $esp_mb MiB: rebuild without --boot-only"
    dd if="$ESP" of="$IMG" bs=1M seek=1 conv=notrunc status=none
    info "Done: boot partition of $IMG replaced"
    echo "    onto a written stick:  sudo dd if=$IMG of=/dev/sdX bs=1M skip=1 seek=1 count=$esp_mb conv=fsync"
    exit 0
fi

# ---- disk image: GPT, boot partition, model partition (ext4, never mounted writable) --
data_mb=$(( (data_bytes + data_bytes / 100) / 1048576 + 32 ))
total_mb=$(( 1 + esp_mb + data_mb + 1 ))
info "Writing $IMG ($total_mb MiB: boot $esp_mb MiB, model $data_mb MiB)"
rm -f "$IMG"
truncate -s "${total_mb}M" "$IMG"
sgdisk -o -n "1:1M:+${esp_mb}M" -t 1:ef00 -c 1:LLMBOOT \
          -n "2:$(( 1 + esp_mb ))M:+${data_mb}M" -t 2:8300 -c 2:LLMDATA "$IMG" > /dev/null
dd if="$ESP" of="$IMG" bs=1M seek=1 conv=notrunc status=none
mke2fs -q -F -t ext4 -L LLMDATA -m 0 -T largefile4 -O '^has_journal,^resize_inode' \
    -E "offset=$(( (1 + esp_mb) << 20 )),root_owner=0:0" -d "$WORK/data" "$IMG" "${data_mb}M"

info "Done: $IMG"
echo "    test it:   stick/vm.sh --img $IMG"
echo "    write it:  stick/write-usb.sh $IMG /dev/sdX"
