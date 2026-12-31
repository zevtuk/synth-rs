// Zero-delay checks against the PDK UDP and SRAM models.
module tb;
  reg clk, d, en, rn, cs, wr;
  reg [7:0] addr;
  reg [63:0] data, mask;
  wire [5:0] q;
  wire high_q, low_q, eq, gck;
  wire [21:0] tag;
  wire [63:0] line;

  IHP_DFF f0(clk,d,q[0]);
  IHP_DFFE f1(clk,d,en,q[1]);
  IHP_DFFRN f2(clk,d,rn,q[2]);
  IHP_DFFERN f3(clk,d,en,rn,q[3]);
  IHP_DFFSN f4(clk,d,rn,q[4]);
  IHP_DFFESN f5(clk,d,en,rn,q[5]);
  sg13g2_dlhq_1 high_latch(.GATE(clk),.D(d),.Q(high_q));
  IHP_LATN low_latch(clk,d,low_q);
  IHP_ICGQ gate(clk,d,eq,gck);
  IHP_RAM256X22 tags(clk,cs,wr,addr,data[21:0],mask[21:0],tag);
  IHP_RAM256X64 lines(clk,cs,wr,addr,data,mask,line);

  task automatic cycle(input bit selected, write, input [7:0] a, input [63:0] v, m);
    cs=selected; wr=write; addr=a; data=v; mask=m;
    #2; clk=1; #2; clk=0; #2;
  endtask

  initial begin
    cs=0; clk=0; d=1; en=1; rn=0; #2;
    if (q[5:2]!==4'b1100 || {low_q,eq,gck}!==3'b110) $fatal(1,"reset/transparent");
    rn=1; #1; clk=1; #2;
    if (q!=='1 || {high_q,gck}!==2'b11) $fatal(1,"capture");
    d=0; en=0; #2;
    if ({high_q,low_q,eq,gck}!==4'b0111) $fatal(1,"hold");
    clk=0; #2; clk=1; #2;
    if (q!==6'b101010 || {low_q,eq,gck}!==0) $fatal(1,"enable/gate");
    rn=0; #2;
    if (q!==6'b110010) $fatal(1,"asynchronous reset");
    clk=0; #2;
    cycle(1,1,0,'1,'1);
    cycle(1,1,255,0,'1);
    cycle(1,0,0,0,0);
    if (tag!=='1 || line!=='1) $fatal(1,"read");
    cycle(1,1,255,'1,64'h8000000000200001);
    if (tag!=='1 || line!=='1) $fatal(1,"write hold");
    cycle(0,1,255,0,'1);
    cycle(1,0,255,0,0);
    if (tag!==22'h200001 || line!==64'h8000000000200001) $fatal(1,"bit mask");
    if (tags.ram.A_BM[31:22]!==0 || tags.ram.A_DIN[31:22]!==0) $fatal(1,"padding");
    cycle(0,0,0,0,0);
    if (tag!==22'h200001 || line!==64'h8000000000200001) $fatal(1,"idle hold");
    $display("PASS storage and register models");
    $finish;
  end
endmodule
