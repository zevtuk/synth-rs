module tb;
    logic [7:0] data;
    logic [2:0] idx;
    logic signed [1:0] pos;
    wire [7:0] copied;
    wire [1:0] picked, down, up;
    wire [4:0] edited;
    wire guarded;
    logic [4:0] expected;
    integer shift;
    arrays dut(data,idx,pos,copied,picked,edited,guarded,down,up);
    initial begin
        for (int i=0; i<8192; i++) begin
            {data,idx,pos}=i[12:0];
            #1;
            expected=data[4:0];
            if (idx < 5) expected[idx]=data[7];
            expected[idx[1:0] +: 2]=data[6:5];
            shift = 2 + $signed(pos);
            if (copied !== data || picked !== data[{~idx[1],idx[0],1'b0} +: 2] ||
                edited !== expected || guarded !== (idx < 5 ? data[idx] : 1'b0) ||
                down !== data[shift +: 2] || up !== data[3-shift +: 2])
                $fatal(1,"case %0d: got %h %h %h %b %h %h", i,copied,picked,edited,guarded,down,up);
        end
        $display("PASS 8192");
        $finish;
    end
endmodule
