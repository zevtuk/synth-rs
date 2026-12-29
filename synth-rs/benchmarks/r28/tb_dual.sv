module tb;
    logic rclk,wclk,we;
    logic [1:0] ra,wa;
    logic [7:0] wd,expected,rows[0:3];
    wire [7:0] rd;
    dual dut(rclk,wclk,we,ra,wa,wd,rd);
    initial begin
        rclk=0; wclk=0; we=1; ra=0;
        for (int i=0;i<4;i++) begin
            wa=i[1:0]; wd=8'hac ^ i[7:0]; rows[wa]=wd;
            #1; wclk=1; #1; wclk=0;
        end
        expected=rows[0]; #1; rclk=1; #1; rclk=0;
        for (int i=0;i<512;i++) begin
            {ra,wa,we}=i[6:2];
            wd=8'(i*73+21); #1;
            if (rd!==expected) $fatal(1,"unstable read %d",i);
            if (i[1]) expected=rows[ra];
            if (i[0] && we) rows[wa]=wd;
            {rclk,wclk}=i[1:0]; #1;
            if (rd!==expected) $fatal(1,"RAM mismatch %d",i);
            rclk=0; wclk=0;
        end
        $display("PASS dual"); $finish;
    end
endmodule
