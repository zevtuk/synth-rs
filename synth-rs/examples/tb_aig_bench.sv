module tb_aig_bench;
    reg [3:0] a, b;
    reg [2:0] sel;
    wire [4:0] sum;
    wire lt, pick, all_set, distributed, factored;
    wire [7:0] pool = {b,a};
    aig_bench dut(a,b,sel,sum,lt,pick,all_set,distributed,factored);
    integer i;
    initial begin
        for (i=0; i<2048; i=i+1) begin
            {a,b,sel}=i[10:0];
            #1;
            if (sum !== ({1'b0,a}+{1'b0,b}) || lt !== (a<b) ||
                pick !== pool[sel] || all_set !== (&pool) ||
                distributed !== (a[0] && (|b[3:2])) || factored !== distributed)
                $fatal(1,"a=%h b=%h sel=%d got %h",a,b,sel,
                       {sum,lt,pick,all_set,distributed,factored});
        end
        $display("PASS: aig_bench 2048 vectors");
    end
endmodule
