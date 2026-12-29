module boot(input ca,cb,ra,rb_n,d,output x,y);
    reg a=1,b=0;
    always @(posedge ca) if(ra) a<=0; else a<=d;
    always @(posedge cb) if(!rb_n) b<=1; else b<=a;
    assign x=a;
    assign y=b;
endmodule
