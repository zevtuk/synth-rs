module tb;
    logic [7:0] data;
    wire [7:0] flat, edited, defaults, positional;
    wire [5:0] ext;
    wire match;
    wire [1:0] lanes;
    packet dut(data, flat, edited, defaults, positional, ext, match, lanes);
    initial begin
        for (int i = 0; i < 256; i++) begin
            data = i[7:0];
            #1;
            if (flat !== data ||
                edited !== {data[7:6], ~data[5:3], data[2], data[7], data[0]} ||
                defaults !== {5'b0, data[5:3]} ||
                positional !== {data[1:0],data[4:2],data[7:5]} ||
                ext !== {{3{data[5]}},data[5:3]} ||
                match !== (data[7:6] == 2'b10) ||
                lanes !== {data[5],data[2]})
                $fatal(1, "packet %0h: %h %h %h %h %h %b %b", data, flat,
                       edited, defaults, positional, ext, match, lanes);
        end
        $display("PASS 256");
        $finish;
    end
endmodule
