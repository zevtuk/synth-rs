`timescale 1ns/1ps
module tb;
    bit clk;
    bit signed [15:0] bmpw, bmph, x, y, offx, offy;
    wire [23:0] addr;
    wire clip;
    bitmap_addr dut(.*);
    integer checks, cycles;
    shortint px, py;
    bit [23:0] expected_addr;
    bit expected_clip;
    bit [31:0] rng = 32'h45af13c7;
    bit [95:0] vector;
    task automatic tick(input shortint w,h,u,v,dx,dy);
        begin
            bmpw=w; bmph=h; x=u; y=v; offx=dx; offy=dy;
            #4 clk = 1;
            #1;
            if (cycles >= 2) begin
                if ({clip,addr} !== {expected_clip,expected_addr})
                    $fatal(1,"cycle=%0d expected=%h got=%h",cycles,
                           {expected_clip,expected_addr},{clip,addr});
                checks++;
            end
            // Dimensions are sampled one edge after the coordinates.
            // The final unsigned addition zero-extends the 16-bit x lane.
            expected_addr = w * py;
            expected_addr = expected_addr + $unsigned(px);
            expected_clip = px < 0 || py < 0 || px >= w || py >= h;
            px = u + dx;
            py = v + dy;
            cycles++;
            #5 clk = 0;
        end
    endtask
    initial begin
        cycles=0;
        checks=0;
        tick(640,480,0,0,0,0);
        tick(640,480,639,479,0,0);
        tick(640,480,640,480,0,0);
        tick(640,480,0,0,-1,-1);
        tick(640,480,32767,-32768,1,-1);
        tick(32767,32767,-32768,32767,0,0);
        tick(-32768,0,10,10,-3,1);
        tick(8,12,1,1,0,0);
        repeat (2040) begin
            for (integer lane=0; lane<6; lane++) begin
                rng = rng * 1664525 + 1013904223;
                vector[16*lane +: 16] = rng[31:16];
            end
            tick(vector[15:0],vector[31:16],vector[47:32],
                 vector[63:48],vector[79:64],vector[95:80]);
        end
        repeat (2) tick(640,480,0,0,0,0);
        $display("PASS %0d",checks);
    end
endmodule
