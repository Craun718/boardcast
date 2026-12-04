#!/bin/sh
# Compile the Metal shaders the local model carries the way the systems it runs on compile them. llama.cpp is built
# with GGML_METAL_EMBED_LIBRARY (scripts/build-llama-embedded.sh, and upstream's Mac builds), so no metallib ships:
# the shaders go in as source, and the system's own Metal compiler builds them each time the model starts. An older
# system's compiler can refuse what a newer one takes, and then the model does not start: alcyo-b11954-3's bfloat
# `unary` shaders on macOS and iPadOS 15 (ggml-org/llama.cpp#31272).
#
#   sh scripts/check-metal-shaders.sh shipped ios-arm64|macos-arm64 <dir>   the sources in the libraries the app links
#   sh scripts/check-metal-shaders.sh commit <fork commit> <dir>            the sources at a commit of our fork
#   sh scripts/check-metal-shaders.sh compile <dir> runtime|macos|ios...    compile them
#
# runtime: by this Mac's own Metal compiler, as the app does it (scripts/metal-compile.swift), with bfloat on and, as
# the app falls back to, off. macos, ios: with Xcode's `metal`, bfloat on; ios at the app's deployment target
# (packaging/ios/package.sh). Needs a Mac with Xcode; adds a table to $GITHUB_STEP_SUMMARY when there is one.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
summary=${GITHUB_STEP_SUMMARY:-/dev/null}

shipped() {
  platform=$1 out=$2
  release=$(sed -n 's/^ALCYO_LLAMA_RELEASE_URL = "\(.*\)"$/\1/p' "$root/.cargo/config.toml")
  name=llama-server-embedded-$platform.tar.gz
  wanted=$(awk -v n="$name" '$2 == n { print $1 }' "$root/.cargo/llama-embedded.sha256")
  if [ -z "$release" ] || [ -z "$wanted" ]; then
    echo "no release or checksum for $name in .cargo" >&2
    exit 1
  fi
  work=$(mktemp -d)
  curl -fsSL --retry 8 --retry-all-errors --retry-delay 5 -o "$work/$name" "$release/$name"
  # What the app links, and nothing else: as crates/llama/build.rs checks it.
  echo "$wanted  $work/$name" | shasum -a 256 -c -
  tar -xzf "$work/$name" -C "$work"
  echo "shipped: $(cat "$work/VERSION")"
  python3 "$root/scripts/metal-embedded-sources.py" "$work/lib/libggml-metal.a" "$out"
}

commit() {
  sha=$1 out=$2
  work=$(mktemp -d)
  git init -q "$work/src"
  git -C "$work/src" fetch -q --depth 1 https://github.com/HsiangNianian/llama.cpp.git "$sha"
  git -C "$work/src" -c advice.detachedHead=false checkout -q FETCH_HEAD
  # Only the Metal backend, embedded as scripts/build-llama-embedded.sh builds it.
  cmake -S "$work/src" -B "$work/build" -G "Unix Makefiles" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
    -DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF \
    -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF -DLLAMA_BUILD_TOOLS=OFF -DLLAMA_BUILD_SERVER=OFF \
    -DLLAMA_OPENSSL=OFF -DLLAMA_CONNECT=OFF > "$work/cmake.log"
  cmake --build "$work/build" --target ggml-metal -j "$(sysctl -n hw.ncpu)" > "$work/build.log"
  echo "commit: $(git -C "$work/src" rev-parse HEAD)"
  python3 "$root/scripts/metal-embedded-sources.py" "$(find "$work/build" -name libggml-metal.a | head -1)" "$out"
}

# One row of the summary, and the same on the terminal.
row() {
  echo "| $1 | $2 | $3 |" >> "$summary"
  echo "$1, bfloat $2: $3"
}

compile() {
  dir=$1
  shift
  ls "$dir"/*.metal > /dev/null
  failed=0
  {
    echo "### Metal shaders from \`$dir\` on $(sw_vers -productName) $(sw_vers -productVersion), Xcode $(xcodebuild -version | head -1 | cut -d' ' -f2)"
    echo
    echo "| compiled by | bfloat | result |"
    echo "| --- | --- | --- |"
  } >> "$summary"
  for how in "$@"; do
    case $how in
      runtime)
        bin=$(mktemp -d)/metal-compile
        xcrun swiftc -O -o "$bin" "$root/scripts/metal-compile.swift"
        for bf16 in on off; do
          log=$(mktemp)
          status=0
          "$bin" "$bf16" "$dir"/*.metal > "$log" 2>&1 || status=$?
          head -1 "$log"
          case $status in
            0) row "this Mac's Metal (runtime)" "$bf16" "all $(grep -c ': compiled' "$log") compile" ;;
            3)
              row "this Mac's Metal (runtime)" "$bf16" "no Metal device on this runner"
              echo "::warning::no Metal device: the shaders were not compiled the way the app compiles them"
              ;;
            *)
              failed=$((failed + 1))
              row "this Mac's Metal (runtime)" "$bf16" "**failed:** $(grep ': FAILED' "$log" | cut -d: -f1 | tr '\n' ' ')"
              sed -n '/: FAILED/,/: compiled/p' "$log" | grep -v ': compiled' | head -40
              ;;
          esac
        done
        ;;
      macos | ios)
        if [ "$how" = ios ]; then
          min_os=$(sed -n 's/^min_os=//p' "$root/packaging/ios/package.sh")
          set -- -sdk iphoneos metal "-mtargetos=ios$min_os"
          label="Xcode's metal, iOS $min_os"
        else
          set -- -sdk macosx metal
          label="Xcode's metal, macOS"
        fi
        errors=$(mktemp -d)
        # The kinds in parallel: the flash-attention ones take a while each.
        for f in "$dir"/*.metal; do echo "$f"; done | xargs -P "$(sysctl -n hw.ncpu)" -I{} sh -c '
          source=$1
          shift
          kind=$(basename "$source" .metal)
          xcrun "$@" -c -DGGML_METAL_HAS_BF16=1 -DGGML_METAL_EMBED_LIBRARY=1 -o "$0/$kind.air" "$source" 2> "$0/$kind.err" || touch "$0/$kind.failed"
        ' "$errors" {} "$@"
        if ls "$errors"/*.failed > /dev/null 2>&1; then
          failed=$((failed + 1))
          kinds=$(for f in "$errors"/*.failed; do basename "$f" .failed; done | tr '\n' ' ')
          row "$label" on "**failed:** $kinds"
          for f in "$errors"/*.failed; do grep -m3 -A3 'error:' "${f%.failed}.err" || true; done | head -60
        else
          row "$label" on "all $(ls "$errors"/*.air | wc -l | tr -d ' ') compile"
        fi
        ;;
      *)
        echo "no such compiler: $how" >&2
        exit 64
        ;;
    esac
  done
  echo >> "$summary"
  [ "$failed" -eq 0 ]
}

what=${1:-}
[ $# -gt 0 ] && shift
case $what in
  shipped) shipped "$@" ;;
  commit) commit "$@" ;;
  compile) compile "$@" ;;
  *)
    sed -n '8,10p' "$0" >&2
    exit 64
    ;;
esac
