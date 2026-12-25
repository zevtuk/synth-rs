module tb_comb;
    reg [9:0] v;
    wire [31:0] y;
    comb dut(v,y);
    reg signed [3:0] a,b;
    reg [1:0] s;
    reg [4:0] sum, shifted, result;
    reg [3:0] tmp;
    reg [2:0] left, right;
    initial begin
        for (integer i=0; i<1024; i=i+1) begin
            v=i;
            {a,b,s}=v;
            sum=a+b;
            shifted=a >>> s;
            tmp=b ? a^b : a;
            result=0;
            if (s<2) result=tmp+$unsigned(b);
            else if (s==2) result[3:0]=(a && b) ? tmp-1 : ~tmp;
            else result[3:0]=(a<b) ? a : b;
            left=v[9:2] >> (5-s);
            right=v[9:2] >> s;
            #1;
            if (y !== {sum,shifted,tmp,result[3:0],result[4],(result[3:0]==tmp || !a),
                       left,right,a[s],(a<b),($unsigned(a)<s),^b,s})
                $fatal(1,"v=%h got %h",v,y);
        end
        $display("PASS: comb 1024 vectors");
    end
endmodule
