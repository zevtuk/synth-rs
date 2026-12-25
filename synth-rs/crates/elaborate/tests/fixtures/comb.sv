module comb(input wire [9:0] v, output wire [31:0] y);
    wire signed [3:0] a,b;
    wire [1:0] sel;
    wire [0:7] ascending;
    wire [7:0] descending;
    wire signed [4:0] sum, shifted;
    logic [3:0] tmp, result;
    logic carry, flag;
    assign {a,b,sel} = v;
    assign ascending = {a,b};
    assign descending = {a,b};
    assign sum = a + b;
    assign shifted = a >>> sel;
    always_comb begin
        carry = 0;
        tmp = a;
        if (b) tmp = b ^ a;
        case (sel)
            default: result = (a < b) ? a : b;
            2'd0, 2'd1: {carry,result} = tmp + b;
            2'd1: result = 4'hf;
            2'd2: begin
                if (a && b) result = tmp - 1;
                else result = ~tmp;
            end
        endcase
        flag = (result == tmp) || !a;
    end
    assign y = {sum, shifted, tmp, result, carry, flag, ascending[sel +: 3],
                descending[sel +: 3], a[sel], (a < b), (a < sel), ^b, sel};
endmodule
