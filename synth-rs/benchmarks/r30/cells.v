module DFFSN(input CK,D,RN,output reg Q);
    always @(posedge CK or negedge RN) if (!RN) Q<=1; else Q<=D;
endmodule
module DFFESN(input CK,D,E,RN,output reg Q);
    always @(posedge CK or negedge RN) if (!RN) Q<=1; else if(E) Q<=D;
endmodule
module NSDFFES(input CK,D,E,S,output reg Q);
    always @(negedge CK) if (S) Q<=1; else if(E) Q<=D;
endmodule
module NSDFFER(input CK,D,E,R,output reg Q);
    always @(negedge CK) if (R) Q<=0; else if(E) Q<=D;
endmodule
