#!/usr/bin/env bash
# Check SAT and pre-layout reports, then independently simulate the logic.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [[ -z "${SYNTH_RS:-}" ]]; then
    cargo build --locked --release -p synth-rs-cli
    SYNTH_RS="$PWD/target/release/synth-rs"
fi
mkdir -p build
work=$(mktemp -d build/timing.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
for name in timing timing_remap; do
    "$SYNTH_RS" -p "read_liberty examples/techlib/timed.lib; read_verilog examples/$name.sv;
        synth; bitblast; aig; techmap 2; read_sdc examples/$name.sdc;
        report_area; report_timing; equiv; write_verilog $work/before.v;
        optimize_timing; report_area; report_timing; equiv; write_verilog $work/after.v" | tee "$work/log"
    [[ $(grep -c '^candidate: .*proof Equivalent (UNSAT)' "$work/log") == 3 ]]
    [[ $(grep -c '^equiv: .*active mapped proof Equivalent (UNSAT)' "$work/log") == 2 ]]
    if [[ $name == timing ]]; then
        grep -q '^setup: MET worst slack 1.480000 ns' "$work/log"
        grep -q '^optimize_timing: retained k 2 area 6 ' "$work/log"
        cmp "$work/before.v" "$work/after.v"
    else
        grep -q '^setup: VIOLATED worst slack -0.092000 ns' "$work/log"
        grep -q '^remap: pre-layout k 2 -> 3 area 7 -> 5.5 worst slack -0.092000 -> 0.048000 ns' "$work/log"
        grep -q '^setup: MET worst slack 0.048000 ns' "$work/log"
    fi
    # Recover normalized constraints and reproduce the original mapping report.
    sed -n 's|^// SDC ||p' "$work/before.v" > "$work/recovered.sdc"
    "$SYNTH_RS" -p "read_liberty examples/techlib/timed.lib; read_verilog examples/$name.sv;
        synth; bitblast; aig; techmap 2; read_sdc $work/recovered.sdc; report_timing" > "$work/reloaded"
    awk '/^report_timing:/{show=1} show{print} /^setup:/{exit}' "$work/log" > "$work/expected"
    sed -n '/^report_timing:/,$p' "$work/reloaded" | diff -u "$work/expected" -
    for source in "examples/$name.sv" "$work/before.v" "$work/after.v"; do
        iverilog -g2012 -gstrict-expr-width -s "tb_$name" -o "$work/test" "$source" examples/techlib/educational.v "examples/tb_$name.sv"
        vvp -N "$work/test" | tee "$work/sim"
        grep -q "^PASS: $name functional model" "$work/sim"
    done
done
echo "PASS: timing_test"
