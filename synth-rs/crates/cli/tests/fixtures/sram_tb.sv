module tb;
  logic clk,req,we;
  logic [8:0] addr,alt;
  logic [15:0] data,mask;
  wire [15:0] q;
  bank dut(.*);
  logic [15:0] model [0:511];
  logic [15:0] expected;
  task automatic cycle(input bit enable,wr,input logic [8:0] a,input logic [15:0] d,m);
    req=enable; we=wr; addr=a; alt=~a; data=d; mask=m;
    #2;
    if (q!==expected) $fatal(1,"asynchronous output at %d",a);
    clk=1;
    if (enable && wr) begin
      for (int b=0;b<16;b++) begin
`ifdef MASKED
        if (m[b])
`endif
          model[a][b]=d[b];
      end
    end
    if (enable && !wr) expected=model[a];
    #2;
    if (q!==expected) $fatal(1,"addr=%d q=%h expected=%h",a,q,expected);
    clk=0;
    #2;
  endtask
  initial begin
    clk=0;
    for (int i=0;i<512;i++) cycle(1,1,i,16'h725a^i,'1);
    for (int i=511;i>=0;i--) begin
      cycle(1,0,i,0,0);
      cycle(0,1,i,'1,'1);
      cycle(1,1,i,i*93,1<<(i%16));
      cycle(0,0,~i,0,0);
      cycle(1,0,i,0,0);
      cycle(1,1,i,0,0);
      cycle(1,0,i,0,0);
    end
    $finish;
  end
endmodule
