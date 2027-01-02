// Exhaust the upstream Yosys .ys assertions on the generated netlist.
module tb;
    reg [1:0] sel;
    reg [15:0] data;
    wire [4:0] flags;
    lhs_concat_dynamic dut(sel,data,flags[4],flags[3],flags[2],flags[1],flags[0]);
    integer i;
    initial begin
        for (i=0; i<262144; i=i+1) begin
            {sel,data}=i;
            #1;
            if (flags !== 5'b11111) $fatal(1,"input %h flags %b",i,flags);
        end
        $display("PASS 262144");
    end
endmodule
