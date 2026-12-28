module DFFEH_CLRN(input CK, input D, input H, input R, output reg Q);
  always @(posedge CK or negedge R) if (!R) Q <= 0; else if (!H) Q <= D;
endmodule
