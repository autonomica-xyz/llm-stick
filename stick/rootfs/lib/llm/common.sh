# Shared by the boot scripts. Sourced, never executed.
export PATH=/sbin:/bin
STATE=/run/state
LOGS=/run/log

# ev TEXT: one line in the event log (the screen shows its tail) and on the serial port.
ev() {
    read -r _up _ < /proc/uptime
    echo "[${_up%.*}s] $*" >> $LOGS/events
    [ -e $STATE/serial ] && echo "llm-stick: $*" > /dev/ttyS0
    return 0
}

# load_boot_conf: copy llm.conf from the FAT boot partition into RAM once.
load_boot_conf() {
    [ -f $STATE/llm.conf ] && return 0
    mkdir -p /boot
    if dev=$(findfs LABEL=LLMBOOT 2>/dev/null) && mount -t vfat -o ro "$dev" /boot 2>/dev/null; then
        tr -d '\r' < /boot/llm.conf > $STATE/llm.conf 2>/dev/null
        umount /boot
    fi
}

# conf_get KEY: print the last matching value from the global section of llm.conf.
# Model-specific sections are ignored: Wi-Fi is a machine setting, not a model one.
conf_get() {
    load_boot_conf
    [ -f $STATE/llm.conf ] || return 0
    awk -F= -v key="$1" '
        $0 ~ /^\[/ { in_model = ($0 != "[*]"); next }
        in_model { next }
        $1 == key { val = substr($0, length($1) + 2) }
        END { if (val != "") print val }
    ' $STATE/llm.conf
}
