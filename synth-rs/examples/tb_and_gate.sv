`timescale 1ns/1ps

module tb_and_gate;
  logic a_i;
  logic b_i;
  logic y_o;

  and_gate dut (
    .a_i(a_i),
    .b_i(b_i),
    .y_o(y_o)
  );

  integer errors;
  integer i;
  logic expected;
  reg [1023:0] vcd_path;

  initial begin
    errors = 0;

    if ($value$plusargs("VCD=%s", vcd_path)) begin
      $dumpfile(vcd_path);
      $dumpvars(0, tb_and_gate);
    end

    for (i = 0; i < 4; i = i + 1) begin
      a_i = (i >> 1) & 1;
      b_i = i & 1;
      #1;
      expected = a_i & b_i;
      if (y_o !== expected) begin
        $display("FAIL: a_i=%b b_i=%b expected=%b got=%b", a_i, b_i, expected, y_o);
        errors = errors + 1;
      end
    end

    if (errors != 0) begin
      $fatal(1, "tb_and_gate: %0d check(s) failed", errors);
    end

    $display("PASS: tb_and_gate");
    $finish;
  end
endmodule
