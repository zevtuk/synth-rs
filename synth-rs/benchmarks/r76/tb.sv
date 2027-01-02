// The expected read samples the old row even on coincident write edges.
module tb #(parameter integer AW=2);
    localparam integer DEPTH = 1 << AW;
    logic rclk,wclk,we;
    logic [AW-1:0] ra,wa;
    logic [7:0] wd,expected,rows[0:DEPTH-1];
    wire [7:0] rd;
    dual dut(rclk,wclk,we,ra,wa,wd,rd);
    initial begin
        rclk=0; wclk=0; we=1; ra=0;
        for (integer i=0;i<DEPTH;i=i+1) begin
            wa=i[AW-1:0]; wd=8'hac ^ i[7:0]; rows[wa]=wd;
            #1; wclk=1; #1; wclk=0;
        end
        expected=rows[0]; #1; rclk=1; #1; rclk=0;
        for (integer i=0;i<32*DEPTH*DEPTH;i=i+1) begin
            {ra,wa,we}=i[2*AW+2:2];
            wd=8'(i*73+21); #1;
            if (rd!==expected) $fatal(1,"unstable read %d",i);
            if (i[1]) expected=rows[ra];
            if (i[0] && we) rows[wa]=wd;
            {rclk,wclk}=i[1:0]; #1;
            if (rd!==expected) $fatal(1,"RAM mismatch %d",i);
            rclk=0; wclk=0;
        end
        $display("PASS %0d",32*DEPTH*DEPTH);
        $finish;
    end
endmodule
