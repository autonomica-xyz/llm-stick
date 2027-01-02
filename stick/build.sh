#!/usr/bin/env bash
# Builds a USB stick image that boots straight into an OpenAI-compatible inference server.
#
#   UEFI -> shim + GRUB (signed, so Secure Boot can stay on) -> Ubuntu kernel
#        -> initramfs: DHCP on every Ethernet port and Wi-Fi network, llama-server on port 8080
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
#   --remember-wifi add a small third partition that the stick writes to: the Wi-Fi networks
#                   joined on its screen, with their passphrases as plain text, so that it
#                   joins them again at the next boot. Without it the stick is never written
#                   to and a Wi-Fi network has to be picked after every boot.
#   --boot-only     rewrite only the boot partition of an existing image (new scripts,
#                   kernel or llama.cpp); the other partitions and the image's llm.conf are
#                   kept. Prints the command that copies that partition onto a written stick.
#
# Examples:
#   stick/build.sh                                   # both quants: machines from 16 GB up
#   stick/build.sh --quant UD-Q4_K_XL --out out/llm-stick-32g.img   # one quant only
#   stick/build.sh --out out/my-model.img ~/models/my-model.gguf    # any GGUF files
#
# Build host: Ubuntu on x86-64 with the packages
#   shim-signed grub-efi-amd64-signed busybox-static kmod mtools gdisk e2fsprogs cpio zstd
#   wpasupplicant iw python3 cmake ninja-build g++ git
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
SAVE_MB=0               # the partition of --remember-wifi
LLAMA_TAG=b13735        # needs b12969 or newer for Qwen4
LLAMA=$WORK/llama-build/bin
SHIM=/usr/lib/shim/shimx64.efi.dualsigned
GRUB=/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed
MOKMGR=/usr/lib/shim/mmx64.efi
CMDLINE="console=tty0 console=ttyS0,115200n8 loglevel=4 panic=30 usbcore.autosuspend=-1"

die()  { echo "error: $*" >&2; exit 1; }
info() { echo "==> $*"; }
need_arg() { (( $# >= 2 )) || die "$1 requires a value"; }

FILES=()
SETS=()
while (( $# )); do
    case "$1" in
        --repo)    need_arg "$@"; REPO=$2; shift 2 ;;
        --quant)   need_arg "$@"; INCLUDES+=("$2/*.gguf"); shift 2 ;;
        --include) need_arg "$@"; INCLUDES+=("$2"); shift 2 ;;
        --kernel)  need_arg "$@"; KVER=$2; shift 2 ;;
        --out)     need_arg "$@"; IMG=$2; shift 2 ;;
        --set)
            need_arg "$@"
            case ${2%%=*} in
                CTX|THREADS|PORT|PARALLEL|MTP|API_KEY|MODEL|EXTRA_ARGS|WIFI_SSID|WIFI_PSK|WIFI_COUNTRY) [[ $2 == *=* ]] || die "--set needs KEY=VALUE" ;;
                *) die "--set: unknown llm.conf key '${2%%=*}'" ;;
            esac
            SETS+=("$2"); shift 2 ;;
        --remember-wifi) SAVE_MB=16; shift ;;
        --boot-only) BOOT_ONLY=1; shift ;;
        -h|--help) sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"; exit 0 ;;
        -*)       die "unknown option $1" ;;
        *)        FILES+=("$1"); shift ;;
    esac
done

for t in mformat mcopy mmd sgdisk mke2fs cpio zstd depmod modinfo python3 ldd strip busybox \
         wpa_supplicant wpa_cli iw; do
    command -v "$t" > /dev/null || die "$t is not installed"
done
(( BOOT_ONLY && SAVE_MB )) && die "--remember-wifi changes the partitions: it needs a full build, not --boot-only"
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
    # The last line is the snapshot directory: bare, or after "path=" or "path: ", depending
    # on the hf version and on whether it takes its reader for a person.
    snap=$(hf download "$REPO" "${hf_args[@]}" | tail -n 1)
    snap=${snap#*path=}
    snap=${snap#*path: }
    shopt -s nullglob
    for p in "${INCLUDES[@]}"; do
        # shellcheck disable=SC2206   # the pattern is expanded here, inside the snapshot
        matched=("$snap"/$p)
        (( ${#matched[@]} )) || die "no files matched '$p' in $REPO"
        FILES+=("${matched[@]}")
    done
    shopt -u nullglob
fi
data_bytes=0
declare -A PLACED=()            # a file's real path -> its name in the image
(( BOOT_ONLY )) || { rm -rf "$WORK/data"; mkdir -p "$WORK/data"; }
for f in "${FILES[@]}"; do
    [[ -f $f ]] || die "model file not found: $f"
    real=$(readlink -f "$f")
    dst=$WORK/data/$(basename "$f")
    if [[ -n ${PLACED[$real]:-} ]]; then
        [[ ${PLACED[$real]} == "$dst" ]] && continue
        # The same file under a second name, as the n-gram table that the quants of Qwen4
        # share: a hard link, so the image holds it once.
        ln "${PLACED[$real]}" "$dst"
        info "Model file $(basename "$f") (the same file as $(basename "${PLACED[$real]}"), stored once)"
        continue
    fi
    [[ ! -e $dst ]] || die "two different model files share the name '$(basename "$f")'"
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

# Wi-Fi: wpa_supplicant joins the networks, iw switches the card's power saving off.
for t in wpa_supplicant wpa_cli iw; do
    install -m 755 "$(readlink -f "$(command -v $t)")" "$R/sbin/$t"
    copy_libs "$R/sbin/$t"
done

cp -a "$LLAMA"/llama-server "$LLAMA"/llama-fit-params "$LLAMA"/lib{llama,mtmd,ggml}*.so* "$R/opt/llama/"
rm -f "$R"/opt/llama/libllama-{bench,cli}-impl.so
for f in "$R"/opt/llama/*; do
    [[ -L $f ]] && continue
    copy_libs "$LLAMA/$(basename "$f")"
    strip --strip-unneeded "$f"
done

# Drivers for what a laptop or a VM can boot this from and reach a network with, plus
# keyboards and the platform drivers that expose the performance settings. No GPU drivers:
# the screen stays on the firmware framebuffer. Dependencies are added from modules.dep;
# the two ciphers are named because Wi-Fi asks for them only once it joins a network.
MODULE_DIRS=(
    drivers/net/ethernet drivers/net/usb drivers/net/phy drivers/net/mdio drivers/net/pcs
    drivers/net/vmxnet3 drivers/net/hyperv drivers/net/wireless crypto/ccm.ko crypto/cmac.ko
    drivers/usb/host drivers/usb/storage drivers/usb/typec drivers/thunderbolt
    drivers/mmc drivers/misc/cardreader drivers/ata drivers/nvme/host drivers/scsi drivers/hv
    drivers/hid drivers/input/serio drivers/i2c/busses drivers/mfd
    drivers/platform drivers/acpi drivers/cpufreq drivers/thermal drivers/hwmon drivers/powercap
    fs/nls
)
python3 - "$MODS" "${MODULE_DIRS[@]}" > "$WORK/modules.list" << 'EOF'
import re, sys
mods = sys.argv[1]
dirs = tuple("kernel/" + d + ("" if d.endswith(".ko") else "/") for d in sys.argv[2:])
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

# Firmware those drivers ask for (network chips mostly). Of the wired ones, the files the
# modules name, except those over 2 MiB: they belong to data-centre adapters. Of the Wi-Fi
# ones, every file named, whatever its size, and what the names do not say outright.
python3 - "$MODS" "$WORK/modules.list" > "$WORK/firmware.list" << 'EOF'
import glob, os, re, subprocess, sys
mods, FW = sys.argv[1], "/lib/firmware"
paths = open(sys.argv[2]).read().split()
radio = [p for p in paths if p.startswith("kernel/drivers/net/wireless/")]
wired = [p for p in paths if not p.startswith("kernel/drivers/net/wireless/")]

def named(modules):         # the firmware names that modules carry
    out = subprocess.run(["modinfo", "-F", "firmware"] + modules, cwd=mods,
                         capture_output=True, text=True).stdout
    return sorted(set(out.split()))

def on_disk(name):          # NAME as it is in /lib/firmware, compressed or not
    for f in (name, name + ".zst"):
        if os.path.isfile(os.path.join(FW, f)):
            return f

take = set()
for name in named(wired):
    f = on_disk(name)
    if f and os.path.getsize(os.path.join(FW, f)) <= 2 << 20:
        take.add(f)

radio_names = named(radio)
for name in radio_names:
    if "*" in name:         # a directory's worth, as "ath11k/WCN6855/hw2.0/*"
        for p in glob.glob(os.path.join(FW, name)):
            if os.path.isdir(p):
                take.update(os.path.relpath(os.path.join(d, f), FW) for d, _, fs in os.walk(p) for f in fs)
            else:
                take.add(os.path.relpath(p, FW))
        continue
    f = on_disk(name)
    # A name ends in the newest version the driver knows. When that is not there, the
    # driver goes down the versions, and so does this.
    m = re.fullmatch(r"(.*-c?)(\d+)(\.[a-z]+)", name)
    if not f and m:
        for v in range(int(m[2]) - 1, -1, -1):
            f = on_disk(m[1] + str(v) + m[3])
            if f:
                break
    if f:
        take.add(f)

# iwlwifi puts the file name together from the chip revision it finds, and not every
# revision is named in the module. For those: the newest version on disk that is no newer
# than the newest the module names, per way of numbering (-100.ucode, -c101.ucode).
UCODE = re.compile(r"(iwlwifi-.+-(c?))(\d+)\.ucode(\.zst)?")
newest, best = {}, {}
for name in radio_names:
    m = UCODE.fullmatch(name)
    if m:
        newest[m[2]] = max(newest.get(m[2], 0), int(m[3]))
have = {m[1] for m in map(UCODE.fullmatch, take) if m}
for f in os.listdir(FW):
    m = UCODE.fullmatch(f)
    if m and m[1] not in have and best.get(m[1], (-1,))[0] < int(m[3]) <= newest.get(m[2], -1):
        best[m[1]] = (int(m[3]), f)
take.update(f for _, f in best.values())
if radio:
    take.update(f for f in os.listdir(FW) if re.fullmatch(r"iwlwifi-.+\.pnvm(\.zst)?", f))
    take.update(f for f in ("regulatory.db", "regulatory.db.p7s") if os.path.isfile(os.path.join(FW, f)))
print("\n".join(sorted(take)))
EOF
while read -r fw; do
    install -D -m 644 "/lib/firmware/$fw" "$R/lib/firmware/$fw"
done < "$WORK/firmware.list"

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

# ---- disk image: GPT, boot partition, model partition (ext4, never mounted writable), --
# ---- and with --remember-wifi a partition for the Wi-Fi networks ---------------------
data_mb=$(( (data_bytes + data_bytes / 100) / 1048576 + 32 ))
total_mb=$(( 1 + esp_mb + data_mb + SAVE_MB + 1 ))
info "Writing $IMG ($total_mb MiB: boot $esp_mb MiB, model $data_mb MiB$( (( SAVE_MB )) && echo ", Wi-Fi networks $SAVE_MB MiB" ))"
rm -f "$IMG"
truncate -s "${total_mb}M" "$IMG"
parts=(-n "1:1M:+${esp_mb}M" -t 1:ef00 -c 1:LLMBOOT
       -n "2:$(( 1 + esp_mb ))M:+${data_mb}M" -t 2:8300 -c 2:LLMDATA)
(( SAVE_MB )) && parts+=(-n "3:$(( 1 + esp_mb + data_mb ))M:+${SAVE_MB}M" -t 3:8300 -c 3:LLMSAVE)
sgdisk -o "${parts[@]}" "$IMG" > /dev/null
dd if="$ESP" of="$IMG" bs=1M seek=1 conv=notrunc status=none
mke2fs -q -F -t ext4 -L LLMDATA -m 0 -T largefile4 -O '^has_journal,^resize_inode' \
    -E "offset=$(( (1 + esp_mb) << 20 )),root_owner=0:0" -d "$WORK/data" "$IMG" "${data_mb}M"
if (( SAVE_MB )); then
    # The one partition the stick writes to, with a journal: a power cut leaves it whole.
    mke2fs -q -F -t ext4 -L LLMSAVE -m 0 \
        -E "offset=$(( (1 + esp_mb + data_mb) << 20 )),root_owner=0:0" "$IMG" "${SAVE_MB}M"
fi

info "Done: $IMG"
echo "    test it:   stick/vm.sh --img $IMG"
echo "    write it:  stick/write-usb.sh $IMG /dev/sdX"
