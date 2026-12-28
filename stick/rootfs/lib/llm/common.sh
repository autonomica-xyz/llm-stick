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
