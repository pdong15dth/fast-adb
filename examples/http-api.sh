#!/usr/bin/env bash
set -euo pipefail

BASE="${BASE:-http://127.0.0.1:8080}"
SERIAL="${SERIAL:-emulator-5554}"
DEV="$BASE/v1/devices/$SERIAL"

echo "== health =="
curl -s "$BASE/health"; echo

echo "== device info =="
curl -s "$DEV/info"; echo

echo "== compact UI tree =="
curl -s "$DEV/ui-tree?format=compact"; echo

echo "== shell =="
curl -s -X POST "$DEV/shell" -H "Content-Type: application/json" \
  -d '{"command":"echo hello from fast-adb"}'; echo

echo "== tap =="
curl -s -X POST "$DEV/tap" -H "Content-Type: application/json" \
  -d '{"x":540,"y":1200}'; echo

echo "== key =="
curl -s -X POST "$DEV/key" -H "Content-Type: application/json" \
  -d '{"key":"back"}'; echo

echo "== screenshot =="
curl -s "$DEV/screenshot?format=jpeg&quality=80&max_width=1024" -o screen.jpg
ls -lh screen.jpg

echo "== logcat tail =="
curl -s "$DEV/logcat?lines=20"; echo
