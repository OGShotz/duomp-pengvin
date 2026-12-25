#!/usr/bin/env bash
# For tests on a machine without sound: a sound server whose microphone hears something like a voice, and what is
# played goes into heard.raw. Then runs what it is given. Needs pulseaudio, pulseaudio-utils and libasound2-plugins.
set -euo pipefail
room=$(mktemp -d); export XDG_RUNTIME_DIR=$room
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} HOME=$room
chmod 700 "$room"
printf 'pcm.!default pulse\nctl.!default pulse\n' > "$room/.asoundrc"
pulseaudio --daemonize=yes --exit-idle-time=-1 -n -L module-native-protocol-unix -L "module-null-sink sink_name=out" -L "module-null-sink sink_name=mic"
pactl set-default-sink out; pactl set-default-source mic.monitor
python3 - "$room/said.raw" <<'P'
import math, struct, sys
one = []
for i in range(48000):
    t = i / 48000
    voice = sum(math.sin(t * 140 * k * math.tau) / k for k in range(1, 12))
    one.append(int(voice * (0.5 + 0.5 * math.sin(t * 4 * math.tau)) * 6000))
open(sys.argv[1], "wb").write(struct.pack("<48000h", *one) * 600)
P
pacat -p --raw --format=s16le --rate=48000 --channels=1 -d mic "$room/said.raw" & said=$!
export DUOMP_SOUND=$room/heard.raw
parec --raw --format=s16le --rate=48000 --channels=1 --latency-msec=50 -d out.monitor > "$DUOMP_SOUND" & heard=$!
sleep 1
set +e
"$@"; r=$?
kill $said $heard; pulseaudio --kill
python3 - "$DUOMP_SOUND" <<'P'
import array, sys
a = array.array("h"); b = open(sys.argv[1], "rb").read(); a.frombytes(b[:len(b) // 2 * 2])
print("SOUND the loudest that was played:", max((abs(x) for x in a), default=0), "in", len(a) // 48000, "s")
P
exit $r
