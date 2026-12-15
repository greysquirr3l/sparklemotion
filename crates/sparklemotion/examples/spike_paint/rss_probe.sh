#!/bin/sh
# Samples resident memory of one spike_paint run.
# usage: rss_probe.sh <mode> <seconds> [binary]
# Build first: cargo build --release -p sparklemotion --example spike_paint
# Prints "t=<s> rss_mb=<n> graphics=<footprint "IOAccelerator (graphics)" dirty size>" every 5 s, then the run's own timing report.
# Kills the run if RSS passes 12000 MB so a leaking mode cannot exhaust memory.
mode=$1
seconds=$2
bin=${3:-target/release/examples/spike_paint}
out=$(mktemp)
"$bin" --mode "$mode" --seconds "$seconds" >"$out" 2>&1 &
pid=$!
t=0
sleep 2
while kill -0 "$pid" 2>/dev/null; do
    kb=$(ps -o rss= -p "$pid" 2>/dev/null | tr -d ' ')
    if [ -n "$kb" ]; then
        mb=$((kb / 1024))
        graphics=$(footprint -p "$pid" 2>/dev/null | awk '/IOAccelerator \(graphics\)/ {print $1 " " $2}')
        echo "t=$t rss_mb=$mb graphics=${graphics:-n/a}"
        if [ "$mb" -gt 12000 ]; then
            echo "aborted: RSS above 12000 MB"
            kill "$pid"
            break
        fi
    fi
    sleep 5
    t=$((t + 5))
done
wait "$pid" 2>/dev/null
cat "$out"
rm -f "$out"
