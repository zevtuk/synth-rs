#!/usr/bin/env bash
# Compare RTL, word, both bit designs and all four AIG stages with one testbench.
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
  (cd "$ROOT" && cargo build --release --locked -p synth-rs-cli)
  SYNTH_RS="$ROOT/target/release/synth-rs"
fi

mkdir -p "$ROOT/build"
work=$(mktemp -d "$ROOT/build/diff.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

compare_design() {
  local source=$1 tb=$2 top=${3:-} synth=synth
  local word="$work/word.sv" lowered="$work/lowered.sv" optimized="$work/optimized.sv"
  [[ -f "$source" ]] || source="$ROOT/$source"
  [[ -f "$tb" ]] || tb="$ROOT/$tb"
  if [[ -n "$top" ]]; then synth="synth -top $top"; fi
  rm -f "$word" "$lowered" "$optimized" "$work"/{aig,balance,rewrite,sweep}.sv
  "$SYNTH_RS" -p "read_verilog $source; $synth; write_verilog $word;
    bitblast; write_verilog $lowered; const_prop; dce; hashing; equiv; write_verilog $optimized;
    aig; write_verilog $work/aig.sv; balance; cuts; write_verilog $work/balance.sv;
    rewrite; write_verilog $work/rewrite.sv; sweep; stat; equiv; write_verilog $work/sweep.sv" | tee "$work/proof.log"
  local stage
  for stage in bitblast const_prop dce hashing aig balance rewrite sweep; do
    grep -q "^$stage: .*proof Equivalent (UNSAT)$" "$work/proof.log" || {
      echo "error: missing $stage proof for $source" >&2
      exit 1
    }
  done
  for stage in "active" "active AIG"; do
    grep -q "^equiv: bitblast -> $stage proof Equivalent (UNSAT)$" "$work/proof.log" || {
      echo "error: missing end-to-end $stage proof for $source" >&2
      exit 1
    }
  done
  local kind design level
  for kind in original word lowered optimized aig balance rewrite sweep; do
    design="$source"
    if [[ "$kind" != original ]]; then
      design="$work/$kind.sv"
      case "$kind" in
        word) level=word ;;
        lowered|optimized) level=bit ;;
        *) level=aig ;;
      esac
      grep -q "^// synth-rs: $level-level simulation netlist" "$design" || {
        echo "error: expected $level-level Verilog for $kind" >&2
        exit 1
      }
    fi
    iverilog -g2012 -gstrict-expr-width -o "$work/test.vvp" "$design" "$tb"
    vvp -N "$work/test.vvp" | tee "$work/$kind.out"
    grep -q '^PASS' "$work/$kind.out" || {
      echo "error: $kind simulation did not report PASS" >&2
      exit 1
    }
    if [[ "$kind" != original ]]; then
      diff -u "$work/original.out" "$work/$kind.out"
    fi
  done
}

if (( $# == 0 )); then
  compare_design examples/and_gate.sv examples/tb_and_gate.sv
  compare_design examples/controls.sv examples/tb_controls.sv controls
  compare_design examples/aig_bench.sv examples/tb_aig_bench.sv
  compare_design examples/datapath.sv examples/tb_datapath.sv
  compare_design crates/elaborate/tests/fixtures/comb.sv examples/tb_comb.sv
  compare_design crates/elaborate/tests/fixtures/bank.sv examples/tb_bank.sv bank
elif (( $# <= 3 )); then
  compare_design "$1" "${2:-examples/tb_and_gate.sv}" "${3:-}"
else
  echo "usage: $0 [source [testbench [top]]]" >&2
  exit 2
fi
echo "PASS: diff_test"
