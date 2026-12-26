#!/usr/bin/env bash
# Check RTL, word, transformed bit and mapped behavior with the same stimulus.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
if [[ -z "${SYNTH_RS:-}" ]]; then
    cargo build --locked --release -p synth-rs-cli
    SYNTH_RS="$root/target/release/synth-rs"
fi
mkdir -p build
work=$(mktemp -d build/seq.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
for name in fsm feedback memory; do
    case "$name" in
        fsm) transform="fsm; onehot; seqcheck 16 reset" ;;
        feedback) transform=normalize_ff ;;
        memory) transform=hashing ;;
    esac
    "$SYNTH_RS" -p "read_liberty examples/techlib/educational.lib; read_verilog examples/$name.sv;
        synth; write_verilog $work/$name.word.v; bitblast; $transform; equiv; write_verilog $work/$name.bit.v;
        const_prop; dce; hashing; aig; techmap; stat; equiv; write_verilog $work/$name.mapped.v" | tee "$work/log"
    grep -q '^techmap: .*proof Equivalent (UNSAT)' "$work/log"
    grep -q '^equiv: .*active mapped proof Equivalent (UNSAT)' "$work/log"
    case "$name" in
        fsm) grep -q '^onehot: 2 -> 4 registers' "$work/log"
            grep -q '^seqcheck: start Reset depth 16 bounded UNSAT' "$work/log" ;;
        feedback) grep -q '^normalize_ff: extracted 1 enables' "$work/log" ;;
        memory) grep -q '^memory: entries 8 read-first registers 72 proof Equivalent (UNSAT)' "$work/log" ;;
    esac
    for stage in rtl word bit mapped; do
        source="$work/$name.$stage.v"
        models=()
        if [[ $stage == rtl ]]; then source="examples/$name.sv"; fi
        if [[ $stage == mapped ]]; then models=(examples/techlib/educational.v); fi
        iverilog -g2012 -gstrict-expr-width -s "tb_$name" -o "$work/test" "$source" "${models[@]}" "examples/tb_$name.sv"
        vvp -N "$work/test" | tee "$work/$stage.out"
        grep -q '^PASS:' "$work/$stage.out"
        diff -u "$work/rtl.out" "$work/$stage.out"
    done
done

# Compare all feedback forms through both edges and between-edge reset changes.
forms="$work/forms.sv"
cat > "$forms" <<'SV'
module tb;
    reg clk, r, en, d;
    wire [19:0] reference_q, normalized_q;
    integer i;
    task check;
        #1;
        if (reference_q !== normalized_q)
            $fatal(1, "feedback forms %b vs %b", reference_q, normalized_q);
    endtask
    initial begin
        clk=0; #1;
        for (i=0; i<32; i=i+1) begin
            {r,en,d} = {i[0]^i[3],i[1]^i[4],i[2]};
            check;
            clk=1; check;
            clk=0; check;
        end
        if (^reference_q === 1'bx) $fatal(1, "uninitialized register");
        $display("PASS: 20 feedback forms");
    end
SV
i=0
for edge in posedge negedge; do
    for reset in none sync_high sync_low async_high async_low; do
        sense="" guard=""
        case "$reset" in
            sync_high) guard="if(r) q<=1; else" ;;
            sync_low) guard="if(!r) q<=0; else" ;;
            async_high) sense="or posedge r" guard="if(r) q<=0; else" ;;
            async_low) sense="or negedge r" guard="if(!r) q<=1; else" ;;
        esac
        for data in 'en?d:q' 'en?q:d'; do
            cat > "$work/ref$i.sv" <<SV
module ref$i(input clk,r,en,d, output logic q);
    always_ff @($edge clk $sense) $guard q <= $data;
endmodule
SV
            sed "s/module ref$i/module dut$i/" "$work/ref$i.sv" > "$work/input.sv"
            "$SYNTH_RS" -p "read_verilog $work/input.sv; synth; bitblast; normalize_ff; stat; equiv; write_verilog $work/dut$i.v" > "$work/log"
            grep -q '^normalize_ff: extracted 1 enables' "$work/log"
            echo "ref$i a$i(clk,r,en,d,reference_q[$i]); dut$i b$i(clk,r,en,d,normalized_q[$i]);" >> "$forms"
            i=$((i+1))
        done
    done
done
echo endmodule >> "$forms"
iverilog -g2012 -gstrict-expr-width -s tb -o "$work/test" "$forms" "$work"/ref*.sv "$work"/dut*.v
vvp -N "$work/test"
echo "PASS: sequential_test"
