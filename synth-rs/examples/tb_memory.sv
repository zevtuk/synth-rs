module tb_memory;
    reg clk, we;
    reg [2:0] ra, wa;
    reg [7:0] wd;
    wire [7:0] rd;
    reg [7:0] reference [0:7];
    reg [7:0] expected;
    integer checked, collisions;
    memory dut(clk,we,ra,wa,wd,rd);

    task cycle(input enable, input [2:0] r,w, input [7:0] data, input check);
        begin
            we=enable; ra=r; wa=w; wd=data;
            expected=reference[r];
            #1 clk=1;
            #1;
            if(check) begin
                if(rd !== expected) $fatal(1,"read %d expected %h got %h",r,expected,rd);
                checked=checked+1;
                if(enable && r==w) collisions=collisions+1;
            end
            if(enable) reference[w]=data;
            clk=0; #1;
        end
    endtask

    initial begin
        clk=0; checked=0; collisions=0;
        // Unwritten contents are unspecified. Initialize through the write port.
        for(integer i=0;i<8;i=i+1) cycle(1,i,i,8'h50+i,0);
        for(integer w=0;w<8;w=w+1)
            for(integer r=0;r<8;r=r+1) begin
                cycle(1,r,w,8'h80+8*w+r,1);
                cycle(0,w,w,8'hff,1);
            end
        for(integer i=0;i<8;i=i+1) cycle(0,i,0,0,1);
        $display("PASS: memory %0d reads, %0d collisions",checked,collisions);
    end
endmodule
