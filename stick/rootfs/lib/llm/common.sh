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

# load_boot_conf: copies llm.conf from the boot partition into RAM, once that partition is
# there. Whoever reads the copy finds it whole or not at all.
load_boot_conf() {
    [ -f $STATE/llm.conf ] && return 0
    _dev=$(findfs LABEL=LLMBOOT 2> /dev/null) || return 1
    mkdir -p /boot
    mount -t vfat -o ro "$_dev" /boot 2> /dev/null || return 1
    tr -d '\r' < /boot/llm.conf > $STATE/llm.conf.$$ 2> /dev/null && mv $STATE/llm.conf.$$ $STATE/llm.conf
    umount /boot
    [ -f $STATE/llm.conf ]
}

# conf_get KEY: the value llm.conf gives KEY for the machine: the last one before the first
# "[model]" line or after a "[*]" line. Nothing when there is none.
conf_get() {
    [ -f $STATE/llm.conf ] || return 0
    awk -v key="$1" '
        /^\[/ { model = ($0 != "[*]"); next }
        !model && index($0, key "=") == 1 { val = substr($0, length(key) + 2) }
        END { if (val != "") print val }' $STATE/llm.conf
}

# wpa IF COMMAND...: asks the wpa_supplicant that /sbin/llm-net keeps on a Wi-Fi interface.
wpa() {
    _if=$1
    shift
    wpa_cli -p /run/wpa -i "$_if" "$@" 2> /dev/null
}

# wifi_in IF: the name of the Wi-Fi network the interface is in, nothing when it is in none.
wifi_in() {
    wpa "$1" status | awk '/^wpa_state=COMPLETED$/ { joined = 1 } sub(/^ssid=/, "") { name = $0 }
                           END { if (joined) print name }'
}
