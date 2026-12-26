#!/usr/bin/env bash
# Rebuild two self-contained M9 examples in a fresh, ignored directory.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root=$PWD
for tool in cargo rustc iverilog vvp yosys yosys-abc sha256sum tar gzip; do
    command -v "$tool" >/dev/null || { echo "Missing $tool. Handoff incomplete." >&2; exit 1; }
done
cargo build --release --locked -p synth-rs-cli
binary=$(realpath "${CARGO_TARGET_DIR:-$root/target}/release/synth-rs")
[[ -x $binary ]]
export PATH="$(dirname "$binary"):$PATH"
mkdir -p build
work=$(mktemp -d "$root/build/m9.XXXXXXXX")
echo "Evidence directory: $work"

# Record shell-escaped argv, combined raw output and status, including failures.
run() {
    local log=$1 rc=0
    shift
    printf '%q ' "$@" >> commands.sh
    printf '> %q 2>&1\n' "$log" >> commands.sh
    "$@" > "$log" 2>&1 || rc=$?
    printf '%s %s\n' "$rc" "$log" >> status.txt
    if ((rc)); then
        tail -15 "$log" >&2
        return "$rc"
    fi
}

for top in and_gate timing; do
    mkdir "$work/$top"
    (
        cd "$work/$top"
        cp "$root/examples/$top.sv" reference.sv
        cp "$root/examples/tb_$top.sv" bench.sv
        cp "$root/examples/techlib/educational.v" cells.v
        cp "$root/examples/techlib/timed.lib" timed.lib
        cp "$root/../docs/synth-rs/m9/$top.ys" proof.ys
        cp "$root/Cargo.lock" .
        printf '#!/usr/bin/env bash\nset -euo pipefail\n' > commands.sh
        {
            git -C "$root" rev-parse HEAD
            git -C "$root" status --short -- crates Cargo.toml Cargo.lock examples
            cargo -V
            rustc -V
            synth-rs --version
            printf "synth-rs binary SHA256 "
            sha256sum < "$binary"
            yosys -V
            yosys-abc -c version
            iverilog -V
            vvp -V
        } > versions.txt 2>&1
        flow="read_liberty timed.lib; read_verilog reference.sv; synth; bitblast; const_prop; dce; hashing; aig; balance; rewrite; sweep; techmap; stat; report_area"
        if [[ $top == timing ]]; then
            cp "$root/examples/timing.sdc" constraints.sdc
            flow+="; read_sdc constraints.sdc; report_timing"
        else
            echo 'No SDC applied. This combinational example has no clock input. No timing verdict.' > constraints.txt
        fi
        run synth.log synth-rs -p "$flow; equiv; write_verilog mapped.v"
        [[ $(grep -c 'proof Equivalent (UNSAT)' synth.log) == 11 ]]
        grep -q '^equiv: .*active mapped proof Equivalent (UNSAT)' synth.log
        if [[ $top == timing ]]; then
            grep -q '^setup: MET .*unconstrained diagnostics 0' synth.log
        fi
        run rtl.compile.log iverilog -g2012 -gstrict-expr-width -s "tb_$top" -o rtl.sim reference.sv bench.sv
        run rtl.log vvp -N rtl.sim
        run mapped.compile.log iverilog -g2012 -gstrict-expr-width -s "tb_$top" -o mapped.sim mapped.v cells.v bench.sv
        run mapped.log vvp -N mapped.sim
        grep -q '^PASS:' rtl.log
        diff -u rtl.log mapped.log
        rm rtl.sim mapped.sim
        run yosys.log yosys -Q -T -s proof.ys
        grep -q 'SAT proof finished - no model found: SUCCESS!' yosys.log
        if [[ $top == and_gate ]]; then
            run abc.log yosys-abc -c 'cec reference.blif mapped.blif'
            grep -q '^Networks are equivalent' abc.log
        fi

        # Negative control in isolation. Keep the accepted netlist and logs intact.
        mkdir negative
        cp proof.ys cells.v reference.sv negative/
        sed 's/\\NAND2 /\\OR2 /g' mapped.v > negative/mapped.v
        if cmp -s mapped.v negative/mapped.v; then echo "Mutation missing" >&2; exit 1; fi
        (
            cd negative
            rc=0
            yosys -Q -T -s proof.ys > yosys.log 2>&1 || rc=$?
            printf '%s negative/yosys.log (expected nonzero)\n' "$rc" >> ../status.txt
            ((rc != 0))
            grep -q 'proof did fail' yosys.log
            grep -q 'SAT proof finished - model found: FAIL!' yosys.log
            if [[ $top == and_gate ]]; then
                rc=0
                yosys-abc -c 'cec reference.blif mapped.blif' > abc.log 2>&1 || rc=$?
                printf '%s negative/abc.log (expected mismatch)\n' "$rc" >> ../status.txt
                grep -q '^Networks are NOT EQUIVALENT' abc.log
            fi
        )
        {
            echo "Design $top"
            head -1 versions.txt
            grep -E '^(techmap:|report_area:|setup:|equiv:|write_verilog:)' synth.log
            if [[ $top == and_gate ]]; then cat constraints.txt; fi
            echo 'Icarus reference and mapped outputs match'
            cat mapped.log
            grep -E 'Solving problem with|SAT proof finished' yosys.log
            if [[ $top == and_gate ]]; then cat abc.log; fi
            echo 'Negative control with OR2 replacing NAND2'
            grep 'proof did fail' negative/yosys.log
            if [[ $top == and_gate ]]; then cat negative/abc.log; fi
            cat status.txt
        } > ../"$top.txt"
        find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
        sha256sum --check --quiet SHA256SUMS
        cd ..
        tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - "$top" | gzip -n > "$top.tar.gz"
        cat "$top.txt"
    )
done
(cd "$work" && sha256sum *.tar.gz *.txt > SHA256SUMS)
echo "PASS: M9 handoff in $work"
