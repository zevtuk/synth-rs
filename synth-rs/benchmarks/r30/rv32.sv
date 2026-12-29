// Single-cycle RV32I. Separate combinational fetch and word data buses.
// A trap leaves PC and architectural state unchanged until the host intervenes.
module rv32(input clk, rst_n, input [31:0] insn, rdata,
            output logic [31:0] pc, output [31:0] addr, wdata,
            output [3:0] wstrb, output load, trap, retire,
            output [4:0] rd, output [31:0] result);
    wire [6:0] op = insn[6:0];
    wire [2:0] f = insn[14:12];
    wire [6:0] ext = insn[31:25];
    wire [31:0] regs [0:31];
    assign regs[0] = 0;
    for (genvar i=1; i<32; i++) begin: rf
        logic [31:0] q;
        always_ff @(posedge clk or negedge rst_n)
            if (!rst_n) q <= 0;
            else if (rd == i) q <= result;
        assign regs[i] = q;
    end
    wire [31:0] a = regs[insn[19:15]];
    wire [31:0] b = regs[insn[24:20]];
    wire [31:0] imm = {{20{insn[31]}},insn[31:20]};
    wire [31:0] upper = {insn[31:12],12'b0};
    wire [31:0] delta = {{20{insn[31]}},insn[7],insn[30:25],insn[11:8],1'b0};
    wire [31:0] jump = {{12{insn[31]}},insn[19:12],insn[20],insn[30:21],1'b0};
    wire regop=op==7'h33, immediate=op==7'h13, lui=op==7'h37, auipc=op==7'h17;
    wire jal=op==7'h6f, jalr=op==7'h67 && f==0;
    wire branch=op==7'h63 && f!=2 && f!=3;
    wire store=op==7'h23 && f<=2;
    wire reading=op==7'h03 && (f<=2 || f==4 || f==5);
    wire fence=op==7'h0f && f==0;
    wire legal_alu=(regop && (ext==0 || (ext==32 && (f==0 || f==5)))) ||
                   (immediate && ((f!=1 && f!=5) || ext==0 || (f==5 && ext==32)));
    wire [31:0] rhs = regop ? b : imm;
    wire [4:0] count = rhs[4:0];
    wire signed [31:0] sa=a, sr=rhs, sb=b;
    wire signed [31:0] sra=sa >>> count;
    logic [31:0] alu;
    always_comb begin
        case(f)
            0: alu = regop && insn[30] ? a-b : a+rhs;
            1: alu = a << count;
            2: alu = {31'b0,sa<sr};
            3: alu = {31'b0,a<rhs};
            4: alu = a ^ rhs;
            5: alu = insn[30] ? sra : a >> count;
            6: alu = a | rhs;
            default: alu = a & rhs;
        endcase
    end
    wire take = (f[2] ? (f[1] ? a<b : sa<sb) : a==b) ^ f[0];
    wire [31:0] step = pc+4;
    wire [31:0] next_pc = jal ? pc+jump : jalr ? (a+imm)&32'hfffffffe :
                          branch && take ? pc+delta : step;
    wire [31:0] offset = store ? {{20{insn[31]}},insn[31:25],insn[11:7]} : imm;
    assign addr = a + offset;
    wire [4:0] shift = {addr[1:0],3'b0};
    wire [31:0] word = rdata >> shift;
    wire [31:0] loaded = f[1] ? word : f[0] ?
        {{16{word[15] & ~f[2]}},word[15:0]} : {{24{word[7] & ~f[2]}},word[7:0]};
    wire misaligned = (reading || store) &&
                      ((f[0] && addr[0]) || (f[1] && |addr[1:0]));
    wire legal = legal_alu || lui || auipc || jal || jalr || branch || store || reading || fence;
    // ECALL, EBREAK and unsupported encodings all enter the host trap.
    assign trap = rst_n && (!legal || misaligned || |next_pc[1:0]);
    assign retire = rst_n && !trap;
    assign load = retire && reading;
    assign wstrb = retire && store ? ((f==0 ? 4'b0001 : f==1 ? 4'b0011 : 4'b1111) << addr[1:0]) : 0;
    assign wdata = b << shift;
    assign rd = retire && !(branch || store || fence) ? insn[11:7] : 0;
    assign result = lui ? upper : auipc ? pc+upper : jal || jalr ? step : reading ? loaded : alu;
    always_ff @(posedge clk or negedge rst_n)
        if(!rst_n) pc<=0;
        else if(retire) pc<=next_pc;
endmodule
