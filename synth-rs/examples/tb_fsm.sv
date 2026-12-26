module tb_fsm;
    reg clk, rst_n, go;
    wire [1:0] state;
    wire busy;
    reg [1:0] expected;
    integer checks;
    fsm dut(clk,rst_n,go,state,busy);
    task cycle(input run, input advance);
        begin
            rst_n=run; go=advance;
            if(!run) expected=1;
            else case(expected)
                1: if(advance) expected=2;
                2: expected=3;
                3: expected=advance?2:1;
                default: $fatal(1,"unexpected reference state");
            endcase
            #1 clk=1; #1;
            if(state !== expected || busy !== expected[1]) $fatal(1,"expected %d got %d",expected,state);
            checks=checks+1;
            clk=0; #1;
        end
    endtask
    initial begin
        clk=0; checks=0;
        for(integer word=0;word<256;word=word+1) begin
            cycle(0,0);
            for(integer i=0;i<8;i=i+1) cycle(1,word[i]);
        end
        $display("PASS: fsm %0d edges",checks);
    end
endmodule
