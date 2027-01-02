module tb;
    reg sel;
    reg [7:0] base;
    reg [3:0] a,b;
    wire [7:0] y;
    wire idx;
    update dut(1'b0,sel,base,a,b,y,idx);
    integer i;
    reg [7:0] expected;
    initial begin
        for (i=0; i<131072; i=i+1) begin
            {sel,base,a,b}=i;
            expected = base;
            if (sel) expected[7:4] = a+b;
            else expected[3:0] = a+b;
            #1;
            if (y !== expected || idx !== (sel^a[0])) $fatal(1,"input %h",i);
        end
        $display("PASS 131072");
    end
endmodule
