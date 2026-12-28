module calls(input [3:0] a,b, input skip,
             output logic [3:0] first, second, total,
             output [3:0] nested);
    function automatic logic [3:0] step(input logic [3:0] x);
        logic [3:0] plus;
        plus = x + 4'd1;
        if (x[3]) return ~x;
        if (x == 0) return 4'd3;
        return plus;
    endfunction

    task automatic update(input logic [3:0] x, input logic stop,
                          inout logic [3:0] acc, output logic [3:0] prev);
        logic [3:0] old;
        old = acc;
        if (stop) begin
            prev = old;
            return;
        end
        acc = old + step(x);
        prev = old ^ x;
    endtask

    always_comb begin
        logic [3:0] tmp;
        tmp = a;
        update(b, skip, tmp, first);
        update(first, !skip, tmp, second);
        total = tmp;
    end
    assign nested = step(step(b));
endmodule
