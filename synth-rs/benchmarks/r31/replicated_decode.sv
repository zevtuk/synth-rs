// Two copies written together can differ at an arbitrary state boundary.
module replicated_decode(input logic clk, rst_n, load, opcode, output logic y);
    logic valid, instr, instr_alu;
    always_ff @(posedge clk or negedge rst_n)
        if (!rst_n) valid <= 0;
        else if (load) valid <= 1;
    always_ff @(posedge clk)
        if (load) begin
            instr <= opcode;
            instr_alu <= opcode;
        end
    always_comb begin
        y = 0;
        if (valid) begin
            unique case (1'b1)
                !instr:    y = 1;
                instr_alu: y = 0;
                default:   y = 0;
            endcase
        end
    end
endmodule
