module lanes(input [3:0] d, output [3:0] y, output logic parity);
    wire [3:0] inverted = ~d;
    assign y[3:2] = inverted[1:0];
    assign y[1:0] = inverted[3:2];
    always @* begin
        parity = 0;
        for (int i=0; i<4; i=i+1) parity = parity ^ d[i];
    end
endmodule
