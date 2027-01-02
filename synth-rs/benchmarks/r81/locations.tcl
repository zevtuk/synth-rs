read_db global.odb
set out [open locations.txt w]
foreach inst [[ord::get_db_block] getInsts] {
    puts $out "[$inst getName] [$inst getLocation]"
}
close $out
