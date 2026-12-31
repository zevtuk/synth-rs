// Source-only environment. Record the actual pins before each rising edge
// so a faulty implementation cannot change subsequent inputs.
logic [RF_BITS-1:0] rf [0:31];
logic [MEM_BITS-1:0] memory [0:15];
logic [3:0] store_index;
logic seeded, inject, fault_rf, fault_cache;
logic predicted_jal, expected_dummy_wb, saw_loop_exit;
integer direct_jumps, countdown_branches;
localparam logic [RF_BITS-1:0] RF_ZERO = RF_BITS == 39 ? RF_BITS'(39'h2a00000000) : '0;
// Synchronous external cache RAMs. The first unpacked way occupies the high bits.
logic [TAG_BITS-1:0] tags [0:1][0:255], next_tag [0:1];
logic [LINE_BITS-1:0] lines [0:1][0:255], next_line [0:1];
logic [31:0] program_words [0:255];
// Timer requests so far, instruction and data delay minus one, grant permits.
logic [7:0] schedule [0:SAMPLES-1];
logic [1:0] instr_wait, data_wait;
logic [MEM_BITS-1:0] next_instr, next_data;
logic fault_fetch, fault_load, fault_store, mem_fault;
logic accepted_instr, accepted_data, write_data, write_rf;
logic [MEM_BITS-1:0] store_value;
logic [RF_BITS-1:0] rf_value;
logic [4:0] rf_index;

function automatic logic [MEM_BITS-1:0] bus_word(input logic [31:0] data);
  return MEM_BITS'(prim_secded_pkg::prim_secded_inv_39_32_enc(data));
endfunction

function automatic logic [31:0] rom(input logic [31:0] addr);
  // The pinned secure PC checker flags some correctly predicted JALs.
  // Use JALR in clean traces and retain the original JAL in a dedicated trace.
  if (SECURE_PREDICTOR && !predicted_jal && !seeded && addr == 32'hb8)
    rom = 32'h09000067; // jalr x0,0x90(x0)
  else if (SECURE_PREDICTOR && !mem_fault && addr == 0)
    rom = 32'h00000067;
  else if (SECURE_PREDICTOR && mem_fault && addr == 32'h08)
    rom = 32'h00800067;
  else if (SECURE_PREDICTOR && mem_fault && addr == 32'h48)
    rom = 32'h04800067;
  else if (SECURE_PREDICTOR && mem_fault && addr == 32'h7c)
    rom = 32'h04000067;
  else if (seeded && addr >= 32'h90 && addr < 32'h400)
    rom = program_words[addr[9:2]];
  else if (TRIGGER && !seeded && addr >= 32'h1a110800) begin
    case (addr)
      32'h1a110800: rom = 32'h7b002673; // csrr x12,dcsr
      32'h1a110804: rom = 32'h7b1026f3; // csrr x13,dpc
      32'h1a110808: rom = 32'h00079e63; // bne x15,x0,+28 (park on re-entry)
      32'h1a11080c: rom = 32'h10000713; // addi x14,x0,0x100
      32'h1a110810: rom = 32'h7a271073; // csrw tdata2,x14
      32'h1a110814: rom = 32'h7a125073; // csrrwi x0,tdata1,4 (execute)
      32'h1a110818: rom = 32'hffc70713; // addi x14,x14,-4
      32'h1a11081c: rom = 32'h7b171073; // csrw dpc,x14
      32'h1a110820: rom = 32'h7b200073; // dret
      default: rom = 32'h0000006f;
    endcase
  end else case (addr)
    32'hfc: rom = 32'h00100793; // mark successful resume in x15
    32'h100: rom = 32'h00100813; // breakpoint must prevent the x16 write
    32'h00: rom = mem_fault ? 32'h34202673 : 32'h0000006f; // csrr x12,mcause or park
    32'h04: rom = mem_fault ? 32'h341026f3 : 32'h00000013; // csrr x13,mepc
    32'h08: rom = mem_fault ? 32'h0000006f : 32'h00000013;
    32'h7c: rom = mem_fault ? 32'hfc5ff06f : 32'h00000013; // NMI vector: jal x0,0x40
    32'h40: rom = mem_fault ? 32'h74202673 : 32'h00000013; // csrr x12,mncause
    32'h44: rom = mem_fault ? 32'hfc0026f3 : 32'h00000013; // csrr x13,mnval
    32'h48: rom = mem_fault ? 32'h0000006f : 32'h00000013;
    32'h1c: rom = 32'h00148493; // timer vector: addi x9,x9,1
    32'h20: rom = 32'h30200073; // mret
    32'h80: rom = 32'h08000413; // addi x8,x0,128
    32'h84: rom = 32'h30441073; // csrw mie,x8
    32'h88: rom = 32'h30046073; // csrsi mstatus,8
    32'h8c: rom = 32'h74446073; // csrsi mnstatus,8
    32'h90: rom = 32'h00700093; // addi x1,x0,7
    32'h94: rom = 32'h00300113; // addi x2,x0,3
    32'h98: rom = NO_M ? 32'h00e08193 : 32'h022081b3; // addi x3,x1,14 or mul x3,x1,x2
    32'h9c: rom = mem_fault ? 32'h00302623 : 32'h00302023; // sw x3,12 or 0(x0)
    32'ha0: rom = mem_fault ? 32'h00c02203 : 32'h00002203; // lw x4,12 or 0(x0)
    32'ha4: rom = 32'h001202b3; // add x5,x4,x1
    32'ha8: rom = 32'h00320463; // beq x4,x3,+8
    32'hac: rom = 32'h00100393; // skipped
    32'hb0: rom = 32'h00010001; // two compressed NOPs
    32'hb4: rom = NO_M ? 32'hff218313 : 32'h0221c333; // addi x6,x3,-14 or div x6,x3,x2
`ifdef IBEX_TOP_TEST
    32'hb8: rom = 32'h10500073; // WFI until timer or debug wakeup
    32'hbc: rom = 32'h09000067; // jalr x0,0x90(x0)
`else
    32'hb8: rom = 32'hfd9ff06f; // jal x0,-40
`endif
    default: rom = 32'h00000013;
  endcase
endfunction

initial begin
  direct_jumps = 0;
  countdown_branches = 0;
  predicted_jal = $test$plusargs("jal");
  expected_dummy_wb = 0;
  saw_loop_exit = 0;
  fault_fetch = $test$plusargs("fetch");
  fault_load = $test$plusargs("load");
  fault_store = $test$plusargs("store");
  mem_fault = fault_fetch || fault_load || fault_store;
  fault_rf = $test$plusargs("rf");
  fault_cache = $test$plusargs("cache");
  inject = mem_fault || fault_rf || fault_cache;
  seeded = $test$plusargs("seeded");
  if (seeded) begin
    $readmemh("program.hex", program_words);
    $readmemh("schedule.hex", schedule);
  end
  clk_i = 0;
  drive_zero();
  rst_ni = 1;
  cheriot_enable_i = ibex_pkg::IbexMuBiOff;
  mcounteren_writable_i = ibex_pkg::IbexMuBiOn;
  fetch_enable_i = ibex_pkg::IbexMuBiOn;
  #1;
  for (integer cycle=0; cycle<SAMPLES; cycle++) begin
    // Allow the integrated cache to finish its startup invalidation before WFI wakeup.
    integer elapsed;
`ifdef IBEX_TOP_TEST
    elapsed = cycle - 256;
`else
    elapsed = cycle;
`endif
    rst_ni = cycle >= 3 && (seeded || !((elapsed >= 240 && elapsed < 243) ||
                                        (elapsed >= 400 && elapsed < 403)));
    if (!rst_ni) begin
      for (integer i=0; i<32; i++) rf[i] = RF_ZERO;
      for (integer i=0; i<16; i++) memory[i] = bus_word(0);
      instr_wait = 0;
      data_wait = 0;
      instr_rvalid_i = 0;
      data_rvalid_i = 0;
    end
`ifdef IBEX_TOP_TEST
    test_en_i = !seeded && elapsed == 130;
    scan_rst_ni = 1;
    cheriot_enable_shadow_i = ibex_pkg::IbexMuBiOff;
    cheriot_enable_cmp_i = ibex_pkg::IbexMuBiOff;
`else
    ic_scr_key_valid_i = ICACHE && seeded && cycle >= 5;
`endif
    irq_timer_i = seeded ? (rf[9][31:0] < {30'b0, schedule[cycle][7:6]}) :
                           (elapsed >= 180 && elapsed < 230 && rf[9][31:0] == 0);
    debug_req_i = !seeded && (TRIGGER ? (elapsed >= 249 && elapsed < 262) :
                                         (elapsed >= 360 && elapsed < 398));
    instr_gnt_i = 0;
    data_gnt_i = 0;
    #1;
`ifndef IBEX_TOP_TEST
    rf_rdata_a_ecc_i = rf[rf_raddr_a_o];
    rf_rdata_b_ecc_i = rf[rf_raddr_b_o];
    // Corrupt only a check bit on the first read of x1 in the directed loop.
    if (inject && fault_rf && RF_BITS == 39 && rf_raddr_a_o == 1 && rf[1][31:0] == 7) begin
      rf_rdata_a_ecc_i[RF_BITS-1] = ~rf_rdata_a_ecc_i[RF_BITS-1];
      inject = 0;
    end
`endif
    #1;
    instr_gnt_i = rst_ni && instr_req_o && instr_wait == 0 &&
                  (seeded ? schedule[cycle][1] : cycle % 5 != 1);
    data_gnt_i = rst_ni && data_req_o && data_wait == 0 &&
                 (seeded ? schedule[cycle][0] : cycle % 3 != 1);
    #1;
`ifdef IBEX_TOP_TEST
    // At ibex_top the register file is inside the DUT. The array in
    // this driver is a reference updated only by observed writebacks.
    if (rst_ni && (dut.rf_rdata_a != rf[dut.rf_raddr_a] ||
                   dut.rf_rdata_b != rf[dut.rf_raddr_b]))
      $fatal(1, "cycle %d register file read mismatch", cycle);
    gate_expected = test_en_i || !core_sleep_o;
    $display("MON %h", monitor);
`else
    if (SECURE_TARGET && rst_ni && dut.pc_set && dut.pc_mux_id == ibex_pkg::PC_JUMP) begin
      if (!seeded && dut.pc_id == 32'hb8) begin
        if (dut.instr_rdata_id != 32'hfd9ff06f || dut.branch_target_ex != 32'h90)
          $fatal(1, "cycle %d incorrect direct jump", cycle);
        direct_jumps++;
      end
      // With data-independent timing the exit also issues a target update.
      if (seeded && dut.instr_rdata_id == 32'hfe071ee3) begin
        if (dut.branch_target_ex != (countdown_branches < 7 ? dut.pc_id - 4 : dut.pc_id + 4))
          $fatal(1, "cycle %d incorrect countdown target", cycle);
        countdown_branches++;
      end
    end
    if (SECURE_PREDICTOR || SECURE_TARGET) begin
      if (predicted_jal && rst_ni && alert_major_internal_o &&
          (!dut.pc_mismatch_alert || dut.instr_rdata_id != 32'hfd9ff06f))
        $fatal(1, "cycle %d unexpected alert source", cycle);
      if (dummy_instr_wb_o != expected_dummy_wb)
        $fatal(1, "cycle %d incorrect writeback dummy marker", cycle);
      if (dut.en_wb) expected_dummy_wb = dummy_instr_id_o;
      if (dut.nt_branch_mispredict && dut.instr_rdata_id == 32'hfe071ee3)
        saw_loop_exit = 1;
    end
`endif
    $display("ROW %h %h", stimulus, observed);
    accepted_instr = instr_req_o && instr_gnt_i;
    accepted_data = data_req_o && data_gnt_i;
    // Capture request payloads at acceptance. A bus can accept its
    // next request on the cycle that returns the previous response.
    if (!seeded || accepted_instr) next_instr = bus_word(rom(instr_addr_o));
    if (!seeded || accepted_data) next_data = memory[(seeded || mem_fault) ? data_addr_o[5:2] : 4'd0];
    // Flip one check bit in the response to this accepted transaction.
    if (inject && fault_fetch && accepted_instr && instr_addr_o == 32'h98) begin
      next_instr[MEM_BITS-1] = ~next_instr[MEM_BITS-1];
      inject = 0;
    end
    if (inject && accepted_data && (data_we_o ? fault_store : fault_load)) begin
      next_data[MEM_BITS-1] = ~next_data[MEM_BITS-1];
      inject = 0;
    end
    store_index = data_addr_o[5:2];
    write_data = accepted_data && data_we_o;
    store_value = data_wdata_o;
    write_rf = rst_ni && rf_we_wb_o && rf_waddr_wb_o != 0;
    rf_index = rf_waddr_wb_o;
    rf_value = rf_wdata_wb_ecc_o;
`ifndef IBEX_TOP_TEST
    if (ICACHE && seeded) begin
      for (integer way=0; way<2; way++) begin
        if (ic_tag_req_o[way]) begin
          if (ic_tag_write_o) tags[way][ic_tag_addr_o] = ic_tag_wdata_o;
          else next_tag[way] = tags[way][ic_tag_addr_o];
        end
        if (ic_data_req_o[way]) begin
          if (ic_data_write_o) lines[way][ic_data_addr_o] = ic_data_wdata_o;
          else begin
            next_line[way] = lines[way][ic_data_addr_o];
            // Flip a check bit on the first cached read of the countdown instruction.
            for (integer bank=0; bank<2; bank++) begin
              if (inject && fault_cache && LINE_BITS == 78 && next_tag[way][21] &&
                  next_line[way][bank*(LINE_BITS/2) +: 32] == 32'hfff70713) begin
                next_line[way][(bank+1)*(LINE_BITS/2)-1] = ~next_line[way][(bank+1)*(LINE_BITS/2)-1];
                inject = 0;
              end
            end
          end
        end
      end
    end
`endif
    clk_i = 1;
    #1;
`ifdef IBEX_TOP_TEST
    if (dut.clk != gate_expected) $fatal(1, "clock gate mismatch");
    clk_i = 0;
`else
    clk_i = 0;
    if (ICACHE && seeded) begin
      ic_tag_rdata_i = {next_tag[0], next_tag[1]};
      ic_data_rdata_i = {next_line[0], next_line[1]};
    end
`endif
    if (write_rf) rf[rf_index] = rf_value;
    if (write_data) memory[store_index] = store_value;
    instr_rvalid_i = accepted_instr || instr_wait != 0;
    data_rvalid_i = accepted_data || data_wait != 0;
    if (accepted_instr) instr_wait = seeded ? schedule[cycle][5:4] : 0;
    else if (instr_wait != 0) instr_wait = instr_wait - 1'b1;
    if (accepted_data) data_wait = seeded ? schedule[cycle][3:2] : 0;
    else if (data_wait != 0) data_wait = data_wait - 1'b1;
    instr_rvalid_i = instr_rvalid_i && instr_wait == 0;
    data_rvalid_i = data_rvalid_i && data_wait == 0;
    if (!seeded || instr_rvalid_i) instr_rdata_i = next_instr;
    if (!seeded || data_rvalid_i) data_rdata_i = next_data;
    #1;
  end
  if (SECURE_TARGET && !seeded && !mem_fault && direct_jumps != 11)
    $fatal(1, "expected 11 direct jumps, saw %d", direct_jumps);
  if (SECURE_TARGET && seeded && countdown_branches != 8)
    $fatal(1, "expected 8 countdown branches, saw %d", countdown_branches);
  if (SECURE_PREDICTOR && seeded && !saw_loop_exit)
    $fatal(1, "missing misprediction on final countdown branch");
  $finish;
end
