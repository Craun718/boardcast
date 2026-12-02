#!/bin/sh
# Alcyo's latency on this Mac, for the benchmark's headline: how far behind the speech the board's items
# appear, and how fast speech is heard. One command, from the repository root:
#
#   sh eval/bench/latency-mac.sh            # about 1–2 hours on an Apple-silicon Mac; needs ~6 GB free
#
# What it does, under ~/.cache/alcyo-bench (in the repository only the build and a report in eval/reports/):
#   1. builds alcyo-tools and asr-eval, fetches the voice models (checked against their hashes) and the board
#      model the app ships by default, Qwen3-4B-Instruct-2507 Q4_K_M, SHA-256 checked by download-model;
#   2. starts llama.cpp's llama-server (release b11954, Metal) with the desktop app's own flags;
#   3. draws boards for 4 AMI meetings from their manual transcripts as the app does (whole turns, local model),
#      then replays the timings: time to first item, lag behind speech (median, 90th percentile), backlog;
#   4. hears the 9 long meetings of eval/asr (asr-eval hear, speakers told apart, as the app) for RTF.
# It prints a summary and writes everything to ~/.cache/alcyo-bench/mac-<date>/. Send that folder back.
set -eu
ROOT=$(pwd)
[ -f "$ROOT/eval/bench/latency-mac.sh" ] || { echo "run from the repository root"; exit 1; }
[ "$(uname -s)" = Darwin ] || { echo "this script is for macOS"; exit 1; }
BENCH="$HOME/.cache/alcyo-bench"
OUT="$BENCH/mac-$(date +%Y%m%d-%H%M)"
LLAMA_BUILD=b11954
mkdir -p "$OUT" "$BENCH/models" "$BENCH/llama"
export TMPDIR="$BENCH/tmp"; mkdir -p "$TMPDIR"

echo "== machine"
{ sysctl -n machdep.cpu.brand_string; sysctl -n hw.memsize; sw_vers; git -C "$ROOT" rev-parse HEAD; } | tee "$OUT/machine.txt"

echo "== build"
cargo build --release -p alcyo-tools -p alcyo-asr-eval
T="$ROOT/target/release/alcyo-tools"
A="$ROOT/target/release/asr-eval"
"$T" fetch voice
"$T" fetch glyphs
"$T" download-model qwen3-4b-2507 "$BENCH/models"
MODEL="$BENCH/models/Qwen3-4B-Instruct-2507-Q4_K_M.gguf"
shasum -a 256 "$MODEL" | tee "$OUT/model.sha256"

if [ -z "$(find "$BENCH/llama" -type f -name llama-server 2>/dev/null)" ]; then
  curl -fsSL "https://github.com/ggml-org/llama.cpp/releases/download/$LLAMA_BUILD/llama-$LLAMA_BUILD-bin-macos-arm64.tar.gz" | tar -xz -C "$BENCH/llama"
fi
SERVER=$(find "$BENCH/llama" -type f -name llama-server | head -1)
"$SERVER" --version 2>&1 | tail -1 | tee "$OUT/llama-version.txt"

echo "== board"
# The desktop app's flags (alcyo_agent: -c 6144 -np 1 --jinja --cache-ram 1024); Metal takes every layer.
"$SERVER" -m "$MODEL" --host 127.0.0.1 --port 8091 -c 6144 -np 1 --jinja --cache-ram 1024 > "$OUT/llama-server.log" 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null || true' EXIT
i=0; until curl -sf http://127.0.0.1:8091/health > /dev/null; do i=$((i+1)); [ $i -gt 120 ] && { echo "llama-server did not start"; exit 1; }; sleep 2; done

python3 -I eval/bench/fetch.py "$BENCH/data" ami-annotations
python3 -I eval/bench/ami_cases.py "$BENCH/data" reference "$OUT/ami-reference.json"
python3 -I -c "import json,sys; c=json.load(open(sys.argv[1])); json.dump([x for x in c if x['id'] in ('ES2004c','IS1009c','TS3003c','TS3004c')], open(sys.argv[2],'w'))" "$OUT/ami-reference.json" "$OUT/ami-latency.json"
(cd "$OUT" && "$T" agent-eval "$ROOT" board-run.json --cases ami-latency.json --turns --llm http://127.0.0.1:8091 --label mac-qwen3-4b-2507)
python3 -I eval/bench/judge.py timing "$OUT/board-run.json" "$OUT/ami-latency.json" | tee "$OUT/board-timing.json" | tail -12

echo "== hearing"
kill $PID 2>/dev/null || true
"$A" download "$ROOT" --suite meetings
"$A" hear "$ROOT" "$ROOT"/eval/asr/.data/zh-*-meeting.wav "$ROOT"/eval/asr/.data/en-*-call.wav "$ROOT"/eval/asr/.data/en-research-meeting.wav "$ROOT"/eval/asr/.data/ja-health-committee.wav --output "$OUT/hear" | tee "$OUT/hear.txt"

echo "== done: $OUT"
