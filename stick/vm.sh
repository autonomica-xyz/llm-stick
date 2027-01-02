#!/usr/bin/env bash
# Boots the stick image in QEMU/KVM the way a laptop would: UEFI firmware, the image on a
# USB mass-storage device (read-only unless --writable), one Ethernet card with a DHCP
# server behind it.
#
#   stick/vm.sh [options]
#
#   --img FILE       image to boot, or a written stick as /dev/sdX   (default out/llm-stick.img)
#   --mem SIZE       guest RAM                           (default 32G)
#   --smp N          cores, one thread each              (default 8)
#   --nic MODEL      e1000e, e1000, virtio-net-pci, rtl8139, vmxnet3, igb, usb-net  (default e1000e)
#   --bus BUS        how the image is attached: usb, nvme, sata, virtio             (default usb)
#   --secure-boot    firmware with Secure Boot enforced (Microsoft keys enrolled)
#   --writable       let the guest write to the image, as a stick built with --remember-wifi
#                    does. The image file stays as it is: the writes are dropped when the VM
#                    stops.
#   --port N         host port forwarded to the guest's 8080                        (default 18080)
#   --daemon         run in the background: serial log in work/vm/serial.log, serial console on
#                    work/vm/serial.sock, QEMU monitor on work/vm/monitor.sock
#   --stop           stop a --daemon VM
#
# Without --daemon the serial console is on this terminal (a root shell; Ctrl-A X quits).
# The server is reached at http://127.0.0.1:PORT once the log says "ready".
set -euo pipefail

TOP=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
VM=$TOP/work/vm
IMG=$TOP/out/llm-stick.img
MEM=32G; SMP=8; NIC=e1000e; BUS=usb; SB=0; PORT=18080; DAEMON=0; ACCESS=readonly=on

die() { echo "error: $*" >&2; exit 1; }
need_arg() { (( $# >= 2 )) || die "$1 requires a value"; }
while (( $# )); do
    case "$1" in
        --img)  need_arg "$@"; IMG=$2; shift 2 ;;
        --mem)  need_arg "$@"; MEM=$2; shift 2 ;;
        --smp)  need_arg "$@"; SMP=$2; shift 2 ;;
        --nic)  need_arg "$@"; NIC=$2; shift 2 ;;
        --bus)  need_arg "$@"; BUS=$2; shift 2 ;;
        --port) need_arg "$@"; PORT=$2; shift 2 ;;
        --secure-boot) SB=1; shift ;;
        --writable) ACCESS=snapshot=on; shift ;;
        --daemon) DAEMON=1; shift ;;
        --stop)
            [[ -e $VM/pid ]] && kill "$(cat "$VM/pid")" 2> /dev/null && echo stopped
            exit 0 ;;
        -h|--help) sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
done
[[ -f $IMG || -b $IMG ]] || die "$IMG not found (run stick/build.sh)"
[[ -r $IMG ]] || die "$IMG is not readable (for a stick: sudo setfacl -m u:$USER:r $IMG)"
mkdir -p "$VM"

args=(-name llm-stick -cpu host -smp "$SMP,sockets=1,cores=$SMP,threads=1" -m "$MEM" -display none -vga std)
if (( SB )); then
    cp /usr/share/OVMF/OVMF_VARS_4M.ms.fd "$VM/vars.fd"
    args+=(-machine q35,accel=kvm,smm=on -global driver=cfi.pflash01,property=secure,value=on
           -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.secboot.fd)
else
    cp /usr/share/OVMF/OVMF_VARS_4M.fd "$VM/vars.fd"
    args+=(-machine q35,accel=kvm
           -drive if=pflash,format=raw,unit=0,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd)
fi
args+=(-drive "if=pflash,format=raw,unit=1,file=$VM/vars.fd"
       -device qemu-xhci,id=xhci
       -drive "if=none,id=stick,format=raw,$ACCESS,file=$IMG")
case $BUS in
    usb)    args+=(-device usb-storage,bus=xhci.0,drive=stick,removable=on) ;;
    nvme)   args+=(-device nvme,drive=stick,serial=llmstick) ;;
    sata)   args+=(-device ide-hd,drive=stick,bus=ide.0) ;;
    virtio) args+=(-device virtio-blk-pci,drive=stick) ;;
    *) die "unknown bus $BUS" ;;
esac
args+=(-netdev "user,id=n0,hostfwd=tcp:127.0.0.1:$PORT-:8080")
if [[ $NIC == usb-net ]]; then
    args+=(-device usb-net,netdev=n0,bus=xhci.0)
else
    args+=(-device "$NIC,netdev=n0")
fi

if (( DAEMON )); then
    rm -f "$VM/serial.log"
    exec qemu-system-x86_64 "${args[@]}" -daemonize -pidfile "$VM/pid" \
        -chardev "socket,id=ser,path=$VM/serial.sock,server=on,wait=off,logfile=$VM/serial.log" \
        -serial chardev:ser -monitor "unix:$VM/monitor.sock,server,nowait"
fi
exec qemu-system-x86_64 "${args[@]}" -serial mon:stdio
