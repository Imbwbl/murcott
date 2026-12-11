#!/usr/bin/env bash
set -euo pipefail

mkdir -p "${MURCOTT_SONGS_PATH:-/music}"

# Seed one tiny silent tagged WAV file if the mounted music folder is empty,
# so P2P search works immediately out of the box.
if [ -n "${MURCOTT_SEED_SONG:-}" ] && [ -z "$(ls -A "${MURCOTT_SONGS_PATH:-/music}" 2>/dev/null)" ]; then
    python3 - "${MURCOTT_SONGS_PATH:-/music}" "${MURCOTT_SEED_SONG}" <<'PY'
import os, struct, sys

music_dir, spec = sys.argv[1], sys.argv[2]
title, artist, album, filename = (spec.split("|") + ["Demo", "Peer", "Test", "demo.wav"])[:4]

def chunk(fourcc: bytes, payload: bytes) -> bytes:
    pad = b"\x00" if len(payload) % 2 else b""
    return fourcc + struct.pack("<I", len(payload)) + payload + pad

def info_field(fourcc: bytes, value: str) -> bytes:
    return chunk(fourcc, value.encode("utf-8") + b"\x00")

sample_rate = 8000
num_samples = sample_rate * 2  # 2 seconds of silence
fmt = struct.pack("<HHIIHH", 1, 1, sample_rate, sample_rate * 2, 2, 16)
data = b"\x00\x00" * num_samples
info = b"INFO" + info_field(b"INAM", title) + info_field(b"IART", artist) + info_field(b"IPRD", album)
body = b"WAVE" + chunk(b"fmt ", fmt) + chunk(b"data", data) + chunk(b"LIST", info)
riff = b"RIFF" + struct.pack("<I", len(body)) + body

with open(os.path.join(music_dir, filename), "wb") as handle:
    handle.write(riff)
PY
fi

rm -f /tmp/.X99-lock
Xvfb :99 -screen 0 1280x720x24 +extension GLX +render -noreset &
for _ in $(seq 1 50); do
    if [ -S /tmp/.X11-unix/X99 ]; then
        break
    fi
    sleep 0.1
done

fluxbox >/dev/null 2>&1 &
sleep 0.5
x11vnc -display :99 -forever -shared -nopw -rfbport 5900 -xkb -quiet &
websockify --web=/usr/share/novnc 6080 localhost:5900 >/dev/null 2>&1 &

exec /usr/local/bin/murcott "${MURCOTT_APP_NAME:-murcott}"
