#!/usr/bin/env bash
# Compare behavioral RTL and the emitted word netlist with one testbench.
# Usage: scripts/diff_test.sh [source [testbench [top]]]
# Set SYNTH_RS to test a specific executable.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

if [[ -d "$HOME/opt/oss-cad-suite/bin" ]]; then
  export PATH="$HOME/opt/oss-cad-suite/bin:$PATH"
fi

if ! command -v iverilog >/dev/null 2>&1; then
  echo "error: iverilog not found in PATH" >&2
  exit 1
fi
if ! command -v vvp >/dev/null 2>&1; then
  echo "error: vvp not found in PATH" >&2
  exit 1
fi

if [[ -z "${SYNTH_RS:-}" ]]; then
  (cd "$ROOT" && cargo build --locked -p synth-rs-cli)
  SYNTH_RS="$ROOT/target/debug/synth-rs"
fi

mkdir -p "$ROOT/build"
work=$(mktemp -d "$ROOT/build/diff.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

compare_design() {
  local source=$1 tb=$2 top=${3:-} synth=synth
  local net="$work/word.sv"
  [[ -f "$source" ]] || source="$ROOT/$source"
  [[ -f "$tb" ]] || tb="$ROOT/$tb"
  if [[ -n "$top" ]]; then synth="synth -top $top"; fi
  rm -f "$net"
  "$SYNTH_RS" -p "read_verilog $source; $synth; stat; write_verilog $net"
  grep -q '^// synth-rs: word-level simulation netlist' "$net" || {
    echo "error: expected word-level Verilog" >&2
    exit 1
  }
  local kind design
  for kind in original emitted; do
    design="$source"
    if [[ "$kind" == emitted ]]; then design="$net"; fi
    iverilog -g2012 -gstrict-expr-width -o "$work/test.vvp" "$design" "$tb"
    vvp -N "$work/test.vvp" | tee "$work/$kind.out"
    grep -q '^PASS' "$work/$kind.out" || {
      echo "error: $kind simulation did not report PASS" >&2
      exit 1
    }
  done
  diff -u "$work/original.out" "$work/emitted.out"
}

if (( $# == 0 )); then
  compare_design examples/and_gate.sv examples/tb_and_gate.sv
  compare_design examples/controls.sv examples/tb_controls.sv controls
elif (( $# <= 3 )); then
  compare_design "$1" "${2:-examples/tb_and_gate.sv}" "${3:-}"
else
  echo "usage: $0 [source [testbench [top]]]" >&2
  exit 2
fi
echo "PASS: diff_test"
