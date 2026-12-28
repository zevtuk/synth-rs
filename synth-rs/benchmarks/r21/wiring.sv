module invert_all(input [3:0] x, output [3:0] y);
    not inv[3:0](y,x);
endmodule
module cell_pair(input a,b,output y,unused);
    xor g(y,a,b);
    assign unused=b;
endmodule
module wiring(input [0:3] a,input [3:0] b,output [3:0] y,output [7:0] gates);
    wire [3:0] x;
    cell_pair u[3:0](a,b,x,);
    invert_all stage(.*);
    and g0(gates[0],a[0],b[0]);
    or g1(gates[1],a[0],b[0]);
    xor g2(gates[2],a[0],b[0]);
    nand g3(gates[3],a[0],b[0]);
    nor g4(gates[4],a[0],b[0]);
    xnor g5(gates[5],a[0],b[0]);
    buf g6(gates[6],a[0]);
    not g7(gates[7],a[0]);
endmodule
