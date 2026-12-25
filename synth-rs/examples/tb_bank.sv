module tb_bank;
    reg clk, rst_n, sync, en;
    reg [3:0] d, a, b, c, r;
    wire [15:0] y;
    bank dut(clk,rst_n,sync,en,d,y);
    task check;
        #1;
        if (y !== {a,b,c,r}) $fatal(1,"expected %h got %h",{a,b,c,r},y);
    endtask
    initial begin
        clk=0; rst_n=1; sync=1; en=0; d=0;
        #1 rst_n=0; #1 clk=1; #1 clk=0;
        {a,b,c,r}=16'h12f0;
        check();
        for (integer i=0; i<128; i=i+1) begin
            rst_n=(i%19 != 8); sync=(i%17 == 7); en=(i%3 != 1); d=i*7+1;
            if (!rst_n) {a,b}=8'h12;
            check();
            clk=1;
            if (rst_n && en) {a,b}={d,a};
            check();
            clk=0;
            if (sync) {c,r}=8'hf0;
            else begin
                case (d[1:0])
                    0: r=b;
                    1: r=c;
                    2: if (en) r=a;
                endcase
                if (!en) c=c+1;
            end
            check();
        end
        $display("PASS: bank 385 samples");
    end
endmodule
