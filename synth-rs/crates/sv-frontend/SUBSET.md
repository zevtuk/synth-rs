# SystemVerilog frontend subset

## Lexical subset (M1.1–M1.2)

Call `sv_frontend::lex(file, source)` to obtain tokens borrowing the source
text. Each token includes its exact spelling and a half-open byte range
in the named file. Lines and byte columns start at 1. LF starts a new line,
including in CRLF input. A tab occupies one byte. The final EOF has an
empty range at the end of the source.

- ASCII whitespace, line comments and non-nesting block comments separate
  tokens. UTF-8 is allowed in comments.
- Simple identifiers match `[A-Za-z_][A-Za-z0-9_$]*`. Keywords are
  case-sensitive. The lexer classifies supported keywords and rejects
  reserved words outside the subset.
- Integer tokens preserve the optional size, base, explicit signed marker
  and digit string. Decimal integers, based integers (b/o/d/h, optionally
  signed), and unbased '0 and '1 are supported. Whitespace may separate
  the size from the apostrophe and the base from the digits. No integer
  conversion, sizing or sign extension occurs.
- X, Z and don't-care digits are unsupported. Separate a ternary question
  mark from a preceding based literal with whitespace.
- Symbols use longest match. Keyword and symbol tokens are distinguished
  within each category by their text. The exact tables are in
  [lexer.rs](src/lexer.rs).
- The timescale directive used in the AND gate example is preserved as
  one token with two time values separated by a slash. Each accepts
  1, 10 or 100 and s, ms, us, ns, ps or fs. The file parser also preserves
  `` `default_nettype none ``, `` `default_nettype wire `` and `` `resetall ``
  between declarations. All nets require declarations in every mode.
  Other directives, macros,
  escaped identifiers and general system tasks are unsupported.
  A literal string is accepted as the sole argument of a module-level
  `$error` diagnostic, including inside a generate branch.

Lexing returns the first diagnostic with its source span. Malformed tokens
use `E_SYNTAX`, excluded features use `E_UNSUPPORTED`, and a line or column
overflow uses `E_LIMIT`. The parser checks the context of tokens such as `#` and `<=`.

## Syntax trees (M1.3)

[ast.rs](src/ast.rs) defines the source-file tree. `Ast` aliases
`SourceFile`. Identifiers and literal parts borrow the input string.
Each syntax node carries a span directly or through `Spanned<T>`.
Declaration dimensions, parameter values, generate conditions and process
bodies remain syntax. Clocked processes retain events in source
order. The optional second event uses the historical `async_reset`
field. Elaboration identifies the reset from the guard.

## Expressions (M1.4)

`sv_frontend::parse_expr(file, source)` consumes one complete expression.
A semicolon or other trailing token is an error. The parser preserves
parentheses and operator spans. It does no constant folding or width checks.

```text
expression    = binary [ "?" expression ":" expression ]
binary        = operand { binary_op operand }
operand       = [ unary_op ] primary
primary       = integer | identifier { bit_select } [ part_select ]
              | "(" expression ")" | "{" expression { "," expression } "}"
bit_select    = "[" expression "]"
part_select   = "[" expression ( ":" | "+:" | "-:" ) expression "]"
```

The Pratt parser groups operators in the following order, tightest first.
All binary operators associate left. The conditional associates right.
A unary operator takes a primary, so write `!(!a)` for nested negation.

| Group | Operators |
| --- | --- |
| Unary | `+` `-` `!` `~` `&` `~&` `\|` `~\|` `^` `~^` `^~` |
| Power | `**` |
| Product | `*` `/` |
| Sum | `+` `-` |
| Shift | `<<` `>>` `<<<` `>>>` |
| Relational | `<` `<=` `>` `>=` |
| Equality | `==` `!=` |
| Bitwise AND | `&` |
| Bitwise XOR and XNOR | `^` `~^` `^~` |
| Bitwise OR | `\|` |
| Logical AND | `&&` |
| Logical OR | `\|\|` |
| Conditional | `? :` |

Only identifiers can start select chains. A part-select ends the chain.
Replication `{count{expr, ...}}` is an expression with a concatenation
body. Require definite-width members and a nonnegative constant count.
Zero is legal only for a direct member of a nonempty, positive-width
concatenation. Replication cannot be an assignment target.
The Typed RTL path accepts bounded packed procedural bit and indexed
part-select writes, including nested concatenations. All selectors use
their values before the assignment. See the [R77 boundaries](../../benchmarks/r77/README.md).
The only supported system function is `$clog2(expression)`. Its argument
must be constant at elaboration. Division and power require constant
operands. Other calls, hierarchical references, remainder and four-state
operators are outside this subset. Expression trees are
limited to 64 levels including leaves, parentheses and selections.
Exceeding the limit reports `E_LIMIT`.

Run the shared positive corpus through both parsers from this directory.
The Icarus check covers acceptance. Rust tests verify tree structure and spans.

```sh
cargo test -p sv-frontend --test expressions
{
  echo 'module corpus(input [7:0] a,b,c,d,input [1:0] i);'
  awk '{print "wire [31:0] y" NR "; assign y" NR " = " $0 ";"}' tests/expressions.txt
  echo endmodule
} | iverilog -g2012 -tnull /dev/stdin
```

## Procedural statements (M1.5)

`parse_stmt(file, source)` consumes one statement including its delimiters.
Statement nesting is limited to 64 levels independently of expression depth.
An `else` binds to the nearest unmatched `if`. A plain case can have at most
one default arm. Missing branches and incomplete assignments are preserved
for elaboration.

```text
statement = target ( "=" | "<=" ) expression ";"
          | identifier ( "+=" | "-=" ) expression ";"
          | "for" "(" "int" identifier "=" expression ";" expression ";" step ")" statement
          | "begin" { statement } "end"
          | "if" "(" expression ")" statement [ "else" statement ]
          | "case" "(" expression ")" arm { arm } "endcase"
arm       = expression { "," expression } ":" statement
          | "default" [ ":" ] statement
target    = identifier { bit_select } [ part_select ]
          | "{" target { "," target } "}"
```

The parser reads the target before consuming the assignment operator. In
`q <= a <= b;` the first operator is nonblocking assignment and the second
is comparison. Blocking compound updates expand to an assignment and
binary expression. Procedural loops use the generate step syntax below
and require constant bounds in a combinational process. Null statements, named
procedural blocks, other local declarations and timing controls are excluded.

## Modules and declarations (M1.6)

`parse_file(file, source)` consumes a complete compilation unit and retains
the given path. `parse(source)` uses `<input>`. The root covers the full input,
including surrounding comments and whitespace.

```text
file       = { timescale | default_nettype | resetall | parameters | module }
module     = "module" identifier [ header ] [ ports ] ";" { item | region } "endmodule" [ ":" identifier ]
header     = "#" "(" [ [ param_kw ] param_group { "," param_kw param_group } ] ")"
ports      = "(" [ port_group { "," port_group } ] ")"
port_group = ( "input" | "output" ) [ net_kind ] [ sign ] { range } names
item       = instance | conditional | loop | "genvar" names ";"
           | parameters | net_kind [ sign ] { range } net_names ";"
           | "assign" target "=" expression ";"
           | "$error" "(" string_literal ")" ";"
           | "always_comb" statement
           | "always" "@" ( "*" | "(" "*" ")" ) statement
           | ( "always_ff" | "always" ) "@" "(" edge expression [ ( "or" | "," ) edge identifier ] ")" statement
edge       = "posedge" | "negedge"
net_kind   = "wire" [ "logic" ] | "reg" | "logic"
sign       = "signed" | "unsigned"
range      = "[" expression ":" expression "]"
names      = identifier { "," identifier }
net_names  = net_name { "," net_name }
net_name   = identifier [ range | "=" expression ]
parameters = param_kw param_group ";"
param_kw   = "parameter" | "localparam"
param_group = param_type binding { "," binding }
param_type = ( "int" | "integer" ) [ sign ]
           | [ "logic" | "reg" ] [ sign ] { range }
binding    = identifier "=" expression
```

Each grouped declarator gets its own node. The first includes the shared
prefix in its span. Subsequent nodes start at their own name and inherit the
group's type and direction. Packed dimensions keep their original spans.
Clock expressions remain unresolved until elaboration.

Both clocked forms require the same edge list and nonblocking writes.
A two-edge process requires an outer reset `if`, optionally wrapped
in single-statement blocks. Either event may come first. Elaboration
checks the guard, polarity, distinct direct inputs and assigned
constants. Both `always @*` and `always @(*)` produce a wildcard process.
The lexer handles `(*` immediately after an event marker while retaining
attribute diagnostics elsewhere. Explicit level-sensitive lists remain
unsupported. Wildcard events cannot be used with `always_ff`.
One unpacked range is allowed on a module-level `logic` or `reg` declarator
for the [synchronous memory subset](../elaborate/README.md#synchronous-arrays-m7).
One unpacked range is also supported on unsigned wires with static
element accesses. A packed wire declaration can include a continuous
assignment. Each packed `logic` or `reg` declarator may have an initializer.
The AST distinguishes initial values from wire drivers. Elaboration
requires a constant and a clocked target. Publishing initialized
state requires explicit [reset qualification](../../../docs/synth-rs/M14.md). Non-ANSI ports, unpacked
ports, array initialization, additional events and procedural timing
controls produce errors.
An optional endmodule label must match the module name.
The CLI invokes this parser during `synth` before elaboration.

Run the file and statement tests and check the positive RTL with Icarus
from this directory.

```sh
cargo test -p sv-frontend --test modules
iverilog -g2012 -tnull tests/positive/processes.sv ../../examples/and_gate.sv
```

## Generate and hierarchy (M1.7)

```text
region      = "generate" { item } "endgenerate"
conditional = "if" "(" expression ")" block [ "else" block ]
loop        = "for" "(" [ "genvar" ] identifier "=" expression ";"
              expression ";" step ")" block
step        = identifier ( "=" | "+=" | "-=" ) expression
            | identifier ( "++" | "--" ) | ( "++" | "--" ) identifier
block       = item | "begin" [ ":" identifier ] { item } "end" [ ":" identifier ]
instance    = identifier [ "#" connections ] identifier connections ";"
connections = "(" [ named { "," named } | expression { "," expression } ] ")"
named       = "." identifier "(" expression ")"
```

Generate loops and conditionals can appear directly in a module or inside
an explicit region. Explicit regions cannot nest. A closing label requires
a matching opening label. Each region, loop and conditional counts toward
a 16-level nesting limit. This keeps room for nested statement and expression
parsing on the same stack. Excess nesting returns `E_LIMIT`.

One instance per declaration is supported. Parameter overrides and port
connections each use either ordered or named entries. Empty lists are
allowed. Open entries, wildcard and shorthand connections, and instance
arrays are excluded. The AST retains both conditional branches, loop syntax
and unresolved module names. Evaluation, unrolling and binding belong to M2.

## Regression suite (M1.8)

From the Cargo workspace, run the following commands.

```sh
cargo test --workspace
crates/sv-frontend/tests/regress.sh
scripts/diff_test.sh
```

The frontend script requires Cargo and Icarus Verilog on PATH. It runs
the Rust tests, then passes each positive file, the AND gate and a module
wrapping the expression corpus through the frontend and `iverilog -g2012
-tnull`. This checks acceptance only. Each file in `tests/negative` starts
with a comment recording the expected line, byte column and error code.
The script checks for exit 1, empty stdout and the matching diagnostic on
stderr. Some excluded features are valid SystemVerilog outside this subset.

To check one file without the simulator, use the parse-only example.

```sh
cargo run -q -p sv-frontend --example parse_sv -- examples/and_gate.sv
```
