report_check_types -max_capacitance -max_slew -violators -digits 6 > violations.rpt
report_clock_latency -digits 6 > latency.rpt
foreach name $drivers {
    set pin [get_pins $name]
    report_net -digits 6 [get_full_name [get_nets -of_objects $pin]] >> loads.rpt
    report_slews -digits 6 $pin
}
puts "R70 complete"
