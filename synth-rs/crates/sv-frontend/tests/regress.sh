#!/usr/bin/env bash
# Run from any directory. Cargo tests need no simulator; this cross-check does.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test -p sv-frontend
parse_file() {
    cargo run --quiet -p sv-frontend --example parse_sv -- "$1"
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
{
    echo 'module corpus(input [7:0] a,b,c,d,input [1:0] i);'
    awk '{print "wire [31:0] y" NR "; assign y" NR " = " $0 ";"}' tests/expressions.txt
    echo 'endmodule'
} > "$tmp/expressions.sv"

positive=(../../examples/and_gate.sv tests/positive/*.sv "$tmp/expressions.sv")
for file in "${positive[@]}"; do
    parse_file "$file"
    iverilog -g2012 -tnull "$file"
done

negative=(tests/negative/*.sv)
for file in "${negative[@]}"; do
    expected=$(sed -n '1s|^// ||p' "$file")
    status=0
    parse_file "$file" >"$tmp/out" 2>"$tmp/err" || status=$?
    if [[ $status != 1 || -s "$tmp/out" || $(<"$tmp/err") != "$file:$expected: "* ]]; then
        echo "FAIL $file (exit $status), expected $expected" >&2
        cat "$tmp/err" >&2
        exit 1
    fi
done
echo "PASS: ${#positive[@]} files accepted by both parsers, ${#negative[@]} expected frontend failures"
