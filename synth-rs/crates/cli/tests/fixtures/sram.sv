module bank(input logic clk,req,we,input logic [8:0] addr,alt,
            input logic [15:0] data,mask,output logic [15:0] q);
  logic [15:0] mem [0:511];
  logic [15:0] merged;
  assign merged = (data & mask) | (mem[addr] & ~mask);
  always_ff @(posedge clk) if(req) begin
    if(we) mem[addr] <= merged;
    else q <= mem[addr];
  end
endmodule
