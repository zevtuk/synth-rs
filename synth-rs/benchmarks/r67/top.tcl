read_liberty sg13g2_stdcell_typ_1p20V_25C.lib
foreach lib [lsort [glob -nocomplain RM_*.lib]] { read_liberty $lib }
read_verilog flat.v
link_design ibex_top
read_sdc ibex.sdc
foreach kind {max min} {
    foreach clock {root gated} {
        puts "BEGIN_${clock}_$kind"
        report_checks -path_delay $kind -format json -sort_by_slack \
            -group_path_count 20 -endpoint_path_count 1 -path_group $clock
        puts "END_${clock}_$kind"
    }
}
puts R67_DONE
