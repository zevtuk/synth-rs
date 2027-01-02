# R82 · Routed endpoint prediction

Each entry gives hits out of 20 / missing IDs / mean absolute rank error among matches.
The last two columns count recovered and lost bit-level hits relative to weighted bit.
[Methods and decision](README.md)

## default

| View and check | Word | Bit | AIG | Bit + fanout | Bit + overload | CTS | Fanout +/− | Overload +/− |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| typ/open/root setup | 8 / 0 / 13.6 | 10 / 0 / 12.4 | 10 / 0 / 13.1 | 10 / 0 / 12.4 | 10 / 0 / 12.4 | 17 / 0 / 7.0 | +0 / −0 | +0 / −0 |
| typ/open/root hold | 4 / 0 / 91.6 | 3 / 0 / 79.9 | 5 / 0 / 71.8 | 3 / 0 / 79.8 | 3 / 0 / 79.9 | 13 / 0 / 27.1 | +0 / −0 | +0 / −0 |
| typ/open/gated setup | 0 / 0 / 148.6 | 0 / 0 / 1041.6 | 0 / 0 / 556.6 | 0 / 0 / 1041.6 | 0 / 0 / 1041.6 | 15 / 0 / 8.0 | +0 / −0 | +0 / −0 |
| typ/open/gated hold | 0 / 0 / 187.1 | 1 / 0 / 77.8 | 10 / 0 / 57.8 | 1 / 0 / 110.5 | 1 / 0 / 77.8 | 8 / 0 / 22.7 | +0 / −0 | +0 / −0 |
| typ/functional/root setup | 8 / 0 / 13.6 | 10 / 0 / 12.4 | 10 / 0 / 13.1 | 10 / 0 / 12.4 | 10 / 0 / 12.4 | 17 / 0 / 7.0 | +0 / −0 | +0 / −0 |
| typ/functional/root hold | 4 / 0 / 91.7 | 3 / 0 / 79.9 | 5 / 0 / 71.8 | 3 / 0 / 79.8 | 3 / 0 / 79.9 | 13 / 0 / 27.1 | +0 / −0 | +0 / −0 |
| typ/functional/gated setup | 0 / 0 / 148.6 | 0 / 0 / 1041.6 | 0 / 0 / 556.6 | 0 / 0 / 1041.6 | 0 / 0 / 1041.6 | 15 / 0 / 8.0 | +0 / −0 | +0 / −0 |
| typ/functional/gated hold | 0 / 0 / 187.1 | 1 / 0 / 77.8 | 10 / 0 / 57.8 | 1 / 0 / 110.5 | 1 / 0 / 77.8 | 8 / 0 / 22.7 | +0 / −0 | +0 / −0 |
| slow/open/root setup | 8 / 0 / 13.6 | 10 / 0 / 12.4 | 10 / 0 / 13.0 | 10 / 0 / 12.4 | 10 / 0 / 12.4 | 17 / 0 / 7.7 | +0 / −0 | +0 / −0 |
| slow/open/root hold | 4 / 0 / 91.7 | 3 / 0 / 79.7 | 5 / 0 / 71.9 | 3 / 0 / 79.7 | 3 / 0 / 79.7 | 15 / 0 / 11.2 | +0 / −0 | +0 / −0 |
| slow/open/gated setup | 0 / 0 / 150.5 | 0 / 0 / 1043.5 | 0 / 0 / 558.5 | 0 / 0 / 1043.5 | 0 / 0 / 1043.5 | 15 / 0 / 8.5 | +0 / −0 | +0 / −0 |
| slow/open/gated hold | 0 / 0 / 192.2 | 0 / 0 / 78.7 | 10 / 0 / 61.4 | 0 / 0 / 115.2 | 0 / 0 / 78.7 | 7 / 0 / 20.1 | +0 / −0 | +0 / −0 |
| slow/functional/root setup | 8 / 0 / 13.6 | 10 / 0 / 12.4 | 10 / 0 / 13.0 | 10 / 0 / 12.4 | 10 / 0 / 12.4 | 17 / 0 / 7.7 | +0 / −0 | +0 / −0 |
| slow/functional/root hold | 4 / 0 / 91.8 | 3 / 0 / 79.7 | 5 / 0 / 71.9 | 3 / 0 / 79.7 | 3 / 0 / 79.7 | 15 / 0 / 11.2 | +0 / −0 | +0 / −0 |
| slow/functional/gated setup | 0 / 0 / 150.5 | 0 / 0 / 1043.5 | 0 / 0 / 558.5 | 0 / 0 / 1043.5 | 0 / 0 / 1043.5 | 15 / 0 / 8.5 | +0 / −0 | +0 / −0 |
| slow/functional/gated hold | 0 / 0 / 192.2 | 0 / 0 / 78.7 | 10 / 0 / 61.4 | 0 / 0 / 115.2 | 0 / 0 / 78.7 | 7 / 0 / 20.1 | +0 / −0 | +0 / −0 |

## icache

| View and check | Word | Bit | AIG | Bit + fanout | Bit + overload | CTS | Fanout +/− | Overload +/− |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| typ/open/root setup | 11 / 0 / 13.0 | 11 / 0 / 13.0 | 0 / 0 / 50.5 | 11 / 0 / 13.0 | 11 / 0 / 13.0 | 13 / 0 / 7.7 | +0 / −0 | +0 / −0 |
| typ/open/root hold | 7 / 0 / 143.4 | 0 / 0 / 182.8 | 4 / 0 / 185.1 | 0 / 0 / 182.7 | 0 / 0 / 182.8 | 7 / 0 / 61.9 | +0 / −0 | +0 / −0 |
| typ/open/gated setup | 0 / 0 / 1634.4 | 0 / 0 / 1290.5 | 0 / 0 / 820.5 | 0 / 0 / 1290.5 | 0 / 0 / 1290.5 | 17 / 0 / 4.2 | +0 / −0 | +0 / −0 |
| typ/open/gated hold | 0 / 0 / 521.5 | 14 / 0 / 9.1 | 14 / 0 / 22.6 | 0 / 0 / 49.5 | 14 / 0 / 9.1 | 19 / 0 / 3.0 | +0 / −14 | +0 / −0 |
| typ/functional/root setup | 11 / 0 / 13.0 | 11 / 0 / 13.0 | 0 / 0 / 50.5 | 11 / 0 / 13.0 | 11 / 0 / 13.0 | 13 / 0 / 7.7 | +0 / −0 | +0 / −0 |
| typ/functional/root hold | 7 / 0 / 143.8 | 0 / 0 / 182.8 | 4 / 0 / 185.1 | 0 / 0 / 182.7 | 0 / 0 / 182.8 | 7 / 0 / 62.0 | +0 / −0 | +0 / −0 |
| typ/functional/gated setup | 0 / 0 / 1634.4 | 0 / 0 / 1290.5 | 0 / 0 / 820.5 | 0 / 0 / 1290.5 | 0 / 0 / 1290.5 | 17 / 0 / 4.2 | +0 / −0 | +0 / −0 |
| typ/functional/gated hold | 0 / 0 / 521.5 | 14 / 0 / 9.1 | 14 / 0 / 22.6 | 0 / 0 / 49.5 | 14 / 0 / 9.1 | 19 / 0 / 3.0 | +0 / −14 | +0 / −0 |
| slow/open/root setup | 11 / 0 / 10.8 | 11 / 0 / 10.8 | 0 / 0 / 51.8 | 11 / 0 / 10.8 | 11 / 0 / 10.8 | 15 / 0 / 7.4 | +0 / −0 | +0 / −0 |
| slow/open/root hold | 6 / 0 / 149.4 | 0 / 0 / 180.1 | 3 / 0 / 186.6 | 0 / 0 / 180.1 | 0 / 0 / 180.1 | 7 / 0 / 59.7 | +0 / −0 | +0 / −0 |
| slow/open/gated setup | 0 / 0 / 661.0 | 0 / 0 / 994.5 | 0 / 0 / 498.1 | 0 / 0 / 994.5 | 0 / 0 / 994.5 | 8 / 0 / 18.4 | +0 / −0 | +0 / −0 |
| slow/open/gated hold | 0 / 0 / 521.5 | 14 / 0 / 9.2 | 14 / 0 / 22.4 | 0 / 0 / 49.5 | 14 / 0 / 9.2 | 19 / 0 / 2.6 | +0 / −14 | +0 / −0 |
| slow/functional/root setup | 11 / 0 / 10.8 | 11 / 0 / 10.8 | 0 / 0 / 51.8 | 11 / 0 / 10.8 | 11 / 0 / 10.8 | 15 / 0 / 7.4 | +0 / −0 | +0 / −0 |
| slow/functional/root hold | 6 / 0 / 149.9 | 0 / 0 / 180.1 | 3 / 0 / 186.6 | 0 / 0 / 180.1 | 0 / 0 / 180.1 | 7 / 0 / 60.1 | +0 / −0 | +0 / −0 |
| slow/functional/gated setup | 0 / 0 / 661.0 | 0 / 0 / 994.5 | 0 / 0 / 498.1 | 0 / 0 / 994.5 | 0 / 0 / 994.5 | 8 / 0 / 18.4 | +0 / −0 | +0 / −0 |
| slow/functional/gated hold | 0 / 0 / 521.5 | 14 / 0 / 9.2 | 14 / 0 / 22.4 | 0 / 0 / 49.5 | 14 / 0 / 9.2 | 19 / 0 / 2.6 | +0 / −14 | +0 / −0 |

## fifo

| View and check | Word | Bit | AIG | Bit + fanout | Bit + overload | CTS | Fanout +/− | Overload +/− |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| typ/open/root setup | 0 / 0 / 174.3 | 0 / 0 / 164.3 | 2 / 0 / 132.7 | 0 / 0 / 164.3 | 0 / 0 / 164.3 | 0 / 0 / 105.0 | +0 / −0 | +0 / −0 |
| typ/open/root hold | 1 / 0 / 138.1 | 0 / 0 / 181.0 | 1 / 0 / 150.0 | 0 / 0 / 181.0 | 0 / 0 / 181.0 | 1 / 0 / 171.3 | +0 / −0 | +0 / −0 |

## FIFO bit-level ties

Endpoints with the same weighted score and peak load remain tied under both adjustments.

| Check | Score | Peak loads | Tied candidates | In routed worst 20 |
|---|---:|---:|---:|---:|
| Setup | 56 | 256 | 256 | 20 |
| Hold | 11 | 10 | 255 | 20 |

## Analysis cost

Median milliseconds. Each sort covers all three stages and both checks.

| Design | CLI word | CLI bit | CLI AIG | Parse | Weighted sort | Fanout sort | Overload sort |
|---|---:|---:|---:|---:|---:|---:|---:|
| default | 56.944 | 63.521 | 29.146 | 67.978 | 4.135 | 4.220 | 4.299 |
| icache | 66.339 | 71.648 | 33.466 | 87.296 | 5.375 | 5.564 | 5.581 |
| fifo | 1.491 | 2.359 | 1.742 | 4.659 | 0.532 | 0.506 | 0.540 |

For the FIFO, the median first word report finished 5.078 ms after script entry. Median OpenSTA wall times for both checks, including reading the design and parasitics, were 1030.3 ms after CTS and 1092.7 ms after routing.
