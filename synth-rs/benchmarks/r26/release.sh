#!/usr/bin/env bash
# Run from the Cargo workspace. Use separate clean checkouts for parallel jobs.
set -euo pipefail
case "${1-}" in
    native) build=(); tests=(); flags=();;
    slang) build=(--features slang); tests=(--all-features); flags=(--slang)
           export SLANG_PREFIX="${SLANG_PREFIX:-$PWD/build/install}";;
    *) echo "usage: bash benchmarks/r26/release.sh native|slang" >&2; exit 2;;
esac
out="build/release-$1"
mkdir -p "$out"
cargo build --locked --release -p synth-rs-cli "${build[@]}"
cargo build --locked --release -p rtl-lower --examples "${build[@]}"
python3 -B benchmarks/r12/check.py "${flags[@]}" --out "$out" | tee "$out/cases.txt" &
matrix=$!
cargo test --locked --release --workspace "${tests[@]}" -- --include-ignored | tee "$out/tests.txt"
wait "$matrix"
if [[ $1 == slang ]]; then
    target/release/examples/connectivity > "$out/connectivity.txt"
    diff -u benchmarks/r26/connectivity.txt "$out/connectivity.txt"
    diff -u benchmarks/r12/report.md "$out/report.md"
fi
python3 -B benchmarks/r26/audit.py "$1" "$out"
