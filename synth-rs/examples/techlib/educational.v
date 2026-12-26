// Functional simulation models. Supply pins are implicit.

module TIE0(output Y);
  assign Y = 1'b0;
endmodule

module TIE1(output Y);
  assign Y = 1'b1;
endmodule

module BUF(input A, output Y);
  assign Y = A;
endmodule

module INV(input A, output Y);
  assign Y = ~A;
endmodule

module AND2(input A, input B, output Y);
  assign Y = A & B;
endmodule

module NAND2(input A, input B, output Y);
  assign Y = ~(A & B);
endmodule

module OR2(input A, input B, output Y);
  assign Y = A | B;
endmodule

module NOR2(input A, input B, output Y);
  assign Y = ~(A | B);
endmodule

module XOR2(input A, input B, output Y);
  assign Y = A ^ B;
endmodule

module XNOR2(input A, input B, output Y);
  assign Y = A ~^ B;
endmodule

module AND3(input A, input B, input C, output Y);
  assign Y = &{A,B,C};
endmodule

module AOI21(input A, input B, input C, output Y);
  assign Y = ~((A & B) | C);
endmodule

module OAI21(input A, input B, input C, output Y);
  assign Y = ~((A | B) & C);
endmodule

module MUX2(input A, input B, input S, output Y);
  assign Y = S ? B : A;
endmodule

module HA(input A, input B, output S, output CO);
  assign {CO, S} = A + B;
endmodule

module DFF(input CK, input D, output reg Q);
  always @(posedge CK) Q <= D;
endmodule

module DFFN(input CK, input D, output reg Q);
  always @(negedge CK) Q <= D;
endmodule

module DFFE(input CK, input D, input EN, output reg Q);
  always @(posedge CK) if (EN) Q <= D;
endmodule

module DFFRN(input CK, input D, input RN, output reg Q);
  always @(posedge CK or negedge RN) if (!RN) Q <= 0; else Q <= D;
endmodule

module DFFRH(input CK, input D, input R, output reg Q);
  always @(posedge CK or posedge R) if (R) Q <= 0; else Q <= D;
endmodule

module DFFEH_CLR(input CK, input D, input H, input R, output reg Q);
  always @(posedge CK or posedge R) if (R) Q <= 0; else if (!H) Q <= D;
endmodule

module DFFEH_SET(input CK, input D, input H, input R, output reg Q);
  always @(posedge CK or posedge R) if (R) Q <= 1; else if (!H) Q <= D;
endmodule

module SDFFRN(input CK, input D, input RN, output reg Q);
  always @(posedge CK) if (!RN) Q <= 0; else Q <= D;
endmodule

module SDFFSN(input CK, input D, input SN, output reg Q);
  always @(posedge CK) if (!SN) Q <= 1; else Q <= D;
endmodule
