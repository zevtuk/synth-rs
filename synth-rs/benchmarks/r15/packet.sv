module packet(input [7:0] data, output [7:0] flat, edited, defaults, positional,
              output [5:0] ext, output match, output [1:0] lanes);
    typedef enum logic [1:0] {IDLE=2'b00, BUSY=2'b10, DONE=2'b11} state_t;
    typedef struct packed {
        state_t state;
        logic signed [2:0] delta;
    } header_t;
    typedef struct packed {
        header_t hdr;
        logic [0:2] payload;
    } packet_t;
    typedef union packed {
        packet_t pkt;
        logic [7:0] raw;
    } overlay_t;
    overlay_t view;
    packet_t copy, zeroed, ordered;
    logic [0:1][3:0] groups;
    assign view = overlay_t'(data);
    assign groups = data;
    assign flat = view.raw;
    assign ext = view.pkt.hdr.delta;
    assign match = view.pkt.hdr.state == BUSY;
    assign lanes = {groups[0][1],view.pkt.payload[0]};
    always_comb begin
        copy = view.pkt;
        copy.hdr.delta = ~view.pkt.hdr.delta;
        copy.payload[1] = data[7];
    end
    assign edited = copy;
    assign zeroed = '{payload:data[5:3], hdr:'{state:IDLE,default:'0}};
    assign defaults = zeroed;
    assign ordered = '{'{state_t'(data[1:0]), data[4:2]}, data[7:5]};
    assign positional = ordered;
endmodule
