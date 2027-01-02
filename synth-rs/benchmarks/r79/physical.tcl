set cache [expr {$::env(TOP) eq "icache"}]
read_lef ../pdk/sg13g2_tech.lef
read_lef ../pdk/sg13g2_stdcell.lef
if {$cache} {foreach file [lsort [glob ../pdk/RM*.lef]] {read_lef $file}}
foreach lib [lsort [glob *typ*.lib]] {read_liberty $lib}
read_verilog flat.v
link_design ibex_top
read_sdc ibex.sdc
initialize_floorplan -die_area {0 0 1700 1700} -core_area {20 20 1680 1680} -site CoreSite
make_tracks
if {$cache} {
    set i 0
    foreach pos {{80 50} {740 50} {80 1510} {740 1510}} {
        place_macro -macro_name __synth_sram$i.ram -location $pos
        incr i
    }
}
set_routing_layers -signal Metal2-Metal5 -clock Metal3-Metal5
place_pins -hor_layers Metal3 -ver_layers Metal4
foreach {layer res cap} {
    Metal1 8.54576E-03 1e-10
    Metal2 2.53519E-03 1.69121E-04
    Metal3 1.54329E-03 1.82832E-04
    Metal4 6.31424E-04 1.66454E-04
    Metal5 6.84051E-04 8.57431E-05
} {set_layer_rc -layer $layer -resistance $res -capacitance $cap}
set_wire_rc -signal -layer Metal2
set_wire_rc -clock -layer Metal5
proc save_stage {name method} {
    write_db $name.odb
    write_verilog $name.v
    estimate_parasitics -$method -spef_file $name.spef
}
global_placement -density 0.54 -overflow 0.15
detailed_placement
check_placement
save_stage placed placement
clock_tree_synthesis -buf_list {sg13g2_buf_4 sg13g2_buf_8 sg13g2_buf_16} -root_buf sg13g2_buf_16 -sink_clustering_enable -obstruction_aware
detailed_placement
check_placement
save_stage cts placement
global_route -allow_congestion -congestion_iterations 10
save_stage global global_routing
puts R79_DONE
