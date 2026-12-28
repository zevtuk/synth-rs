package sizes;
    typedef logic [2:0] small_t;
    typedef logic [4:0] large_t;
    localparam int DEPTH = 5;
    function automatic int address_bits(input int depth);
        return depth <= 1 ? 1 : $clog2(depth);
    endfunction
endpackage
