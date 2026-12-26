// Two independently usable matches for a shared lookup key.
module tag_match #(parameter W = 8)
    (input [W-1:0] key, tag_a, tag_b, output hit_a, hit_b, multiple);
    assign hit_a = key == tag_a;
    assign hit_b = key == tag_b;
    assign multiple = hit_a && hit_b;
endmodule
