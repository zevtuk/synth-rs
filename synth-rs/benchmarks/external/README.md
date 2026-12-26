# M12 third-party RTL

[sources.zip](sources.zip) contains unmodified Git blobs listed in
[manifest.json](manifest.json). The first directory in each member
name is the project key. Paths beneath it are upstream paths.

| Key | Upstream | License and notices in the bundle |
|---|---|---|
| pulp | ETH Zurich and University of Bologna, PULP common_cells | SHL-0.51 in pulp/LICENSE |
| projectf | Will Green, Project F | MIT in projectf/LICENSE |
| axis | Alex Forencich, verilog-axis | MIT in axis/COPYING and credits in axis/AUTHORS |
| uart | Alex Forencich, verilog-uart | MIT in uart/COPYING and credits in uart/AUTHORS |
| pico | Claire Xenia Wolf, PicoRV32 | ISC in pico/COPYING |

Keep the bundled notices and file headers with the corresponding RTL.
See the [pinned upstream links and reproduction instructions](../../../docs/synth-rs/M12.md#m122--frozen-corpus).
