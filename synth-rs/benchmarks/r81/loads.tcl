read_liberty [lindex [glob sg13*.lib] 0]
foreach lib [lsort [glob -nocomplain RM_*.lib]] { read_liberty $lib }
read_verilog design.v
link_design ibex_top
read_sdc ibex.sdc
read_spef design.spef
foreach name $::env(DRIVERS) {
    if {$name eq "rst_ni"} {
        set net [get_nets rst_ni]
    } else {
        set net [get_nets -of_objects [get_pins $name]]
    }
    puts "DRIVER $name"
    report_net -digits 6 [get_full_name $net]
}
puts R81_DONE
