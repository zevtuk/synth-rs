module stage #(parameter W=4, parameter [W-1:0] INIT='0)
    (input clk, rst_n, en, input [W-1:0] d, output logic [W-1:0] q);
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) q <= INIT;
        else if (en) q <= d;
    end
endmodule

module bank (input clk, rst_n, sync, en, input [3:0] d, output [15:0] y);
    wire [3:0] a,b;
    logic [3:0] c,r;
    generate
        for (genvar i=0; i<2; i++) begin : stages
            localparam W=4;
            if (i==0) begin : first
                stage #(.INIT(i+1),.W(W)) u (.q(a),.d(d),.en(en),.rst_n(rst_n),.clk(clk));
            end else begin : second
                stage #(W,i+1) u (clk,rst_n,en,a,b);
            end
        end
    endgenerate
    always_ff @(negedge clk) begin
        if(sync) begin
            c <= 4'hf;
            r <= 0;
        end else begin
            if(!en) c <= c + 1'b1;
            case (d[1:0])
                0: r <= b;
                1: r <= c;
                2: if (en) r <= a;
            endcase
        end
    end
    assign y = {a,b,c,r};
endmodule
