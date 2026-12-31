// Functional models for storage.cells. No reset, power-up state or timing checks.
module LATP(input G, D, output reg Q);
  always @* if (G) Q <= D;
endmodule
module LATN(input GN, D, output reg Q);
  always @* if (!GN) Q <= D;
endmodule
module ICGQ(input CK, EN, output reg EQ, output GCK);
  always @* if (!CK) EQ = EN;
  assign GCK = CK & EQ;
endmodule

`define SYNTH_STORAGE_RAM(NAME, AB, W) \
module NAME(input CK, CS, WR, input [AB-1:0] A, input [W-1:0] D, WM, output reg [W-1:0] q); \
  reg [W-1:0] mem [0:(1<<AB)-1]; \
  always @(posedge CK) if (CS) begin \
    if (WR) mem[A] <= (D & WM) | (mem[A] & ~WM); \
    else q <= mem[A]; \
  end \
endmodule

`SYNTH_STORAGE_RAM(SRAM256X22, 8, 22)
`SYNTH_STORAGE_RAM(SRAM256X64, 8, 64)
`SYNTH_STORAGE_RAM(SRAM512X16, 9, 16)
`undef SYNTH_STORAGE_RAM
