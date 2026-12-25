#!/usr/bin/env bash
# M0 differential/smoke harness for synth-rs.
#
# NOTE: At M0, `write_verilog` is an identity passthrough of the source text
# loaded by `read_verilog`. This script therefore validates the harness
# plumbing (CLI command shell, file I/O, iverilog/vvp flow, PASS comparison),
# not real synthesis. Real synthesis begins at M1/M2.
#
# Usage: scripts/diff_test.sh [example_path]
#   example_path defaults to examples/and_gate.sv (relative to synth-rs root).
#   The testbench is always examples/tb_and_gate.sv.
#
# Environment:
#   SYNTH_RS   Path to the synth-rs binary. Defaults to target/debug/synth-rs
#              under the synth-rs root; if missing and cargo is available, the
#              script runs `cargo build` there.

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

EXAMPLE="${1:-$ROOT/examples/and_gate.sv}"
if [[ ! -f "$EXAMPLE" && -f "$ROOT/$EXAMPLE" ]]; then
  EXAMPLE="$ROOT/$EXAMPLE"
fi
if [[ ! -f "$EXAMPLE" ]]; then
  echo "error: example file not found: $EXAMPLE" >&2
  exit 1
fi

TB="$ROOT/examples/tb_and_gate.sv"
if [[ ! -f "$TB" ]]; then
  echo "error: testbench file not found: $TB" >&2
  exit 1
fi

if [[ -n "${SYNTH_RS:-}" ]]; then
  if [[ ! -x "$SYNTH_RS" ]]; then
    echo "error: SYNTH_RS is not an executable file: $SYNTH_RS" >&2
    exit 1
  fi
else
  SYNTH_RS="$ROOT/target/debug/synth-rs"
  if [[ ! -x "$SYNTH_RS" ]]; then
    if command -v cargo >/dev/null 2>&1; then
      echo "diff_test: building synth-rs with cargo..."
      (cd "$ROOT" && cargo build)
    else
      echo "error: synth-rs binary not found at $SYNTH_RS and cargo is not installed; build it first or set SYNTH_RS" >&2
      exit 1
    fi
  fi
fi

if [[ ! -x "$SYNTH_RS" ]]; then
  echo "error: synth-rs binary is not executable: $SYNTH_RS" >&2
  exit 1
fi

BUILD_DIR="$ROOT/build"
mkdir -p "$BUILD_DIR"

NETLIST="$BUILD_DIR/m0_netlist.sv"
ORIG_VVP="$BUILD_DIR/orig.vvp"
MAPPED_VVP="$BUILD_DIR/mapped.vvp"
ORIG_OUT="$BUILD_DIR/orig.out"
MAPPED_OUT="$BUILD_DIR/mapped.out"

echo "diff_test: example=$EXAMPLE"
echo "diff_test: synth-rs=$SYNTH_RS"

"$SYNTH_RS" -p "read_verilog $EXAMPLE; synth; stat; write_verilog $NETLIST"

# M0 IR_SPEC section 9.1: write_verilog must be byte-identical to the input.
if ! cmp -s "$EXAMPLE" "$NETLIST"; then
  echo "error: emitted netlist is not byte-identical to the input source" >&2
  diff -u "$EXAMPLE" "$NETLIST" >&2 || true
  exit 1
fi

if ! iverilog -g2012 -o "$ORIG_VVP" "$EXAMPLE" "$TB"; then
  echo "error: iverilog failed to compile original example" >&2
  exit 1
fi
if ! vvp "$ORIG_VVP" > "$ORIG_OUT"; then
  echo "error: vvp failed on original example" >&2
  cat "$ORIG_OUT" >&2 || true
  exit 1
fi

if ! iverilog -g2012 -o "$MAPPED_VVP" "$NETLIST" "$TB"; then
  echo "error: iverilog failed to compile emitted netlist" >&2
  exit 1
fi
if ! vvp "$MAPPED_VVP" > "$MAPPED_OUT"; then
  echo "error: vvp failed on emitted netlist" >&2
  cat "$MAPPED_OUT" >&2 || true
  exit 1
fi

if ! grep -q '^PASS' "$ORIG_OUT"; then
  echo "error: original simulation output has no line starting with PASS" >&2
  cat "$ORIG_OUT" >&2
  exit 1
fi
if ! grep -q '^PASS' "$MAPPED_OUT"; then
  echo "error: emitted netlist simulation output has no line starting with PASS" >&2
  cat "$MAPPED_OUT" >&2
  exit 1
fi

if ! diff -u "$ORIG_OUT" "$MAPPED_OUT" >&2; then
  echo "error: simulation outputs differ between original and emitted netlist" >&2
  exit 1
fi

echo "PASS: diff_test"
