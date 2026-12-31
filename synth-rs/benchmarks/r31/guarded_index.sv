module guarded_index(input logic [7:0] data, output logic [31:0] y);
    localparam int unsigned Base = 3;
    always_comb begin
        y = '0;
        for (int i = 0; i < 8; i++)
            if (i >= Base)
                y[i - Base] = data[i];
    end
endmodule
