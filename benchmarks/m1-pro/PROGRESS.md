# Short trials

Each miner searched for the same CREATE2 prefix `deadbeefcafebabe` on an Apple M1 Pro (10 CPU cores, 16 GPU cores). Rates are medians of three trials in **MH/s** after a 10-second warmup. The 30 s reading covers seconds 20–30. The 60 s reading averages the entire trial.

| Miner | CPU 30 s | CPU 60 s | Metal 30 s | Metal 60 s | CPU + Metal 30 s | CPU + Metal 60 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Halite | 147.50 | 147.51 | 319.89 | 319.99 | 435.51 | 435.88 |
| Saltmill | 103.23 | 103.03 | 246.74 | 247.40 | 344.88 | 344.44 |
| Vanity | 30.65 | 30.41 | 139.28 | 140.57 | — | — |
| 1miner | 89.24 | 88.09 | 196.90 | 197.57 | — | — |

Vanity and 1miner run CPU and GPU searches separately. On OpenCL, 1miner reached 199.39 MH/s at 30 s and averaged 199.48 MH/s over 60 s.

Adding ten CPU workers changed the 60-second Metal median by +36.2% for Halite and +39.2% for Saltmill.

Rates are in MH/s. The 30-second column shows the median rate over seconds 20–30 after warmup. Each trial column averages the full 60 seconds.

| Miner | Backend | 30 s | Trial 1 | Trial 2 | Trial 3 | 60 s median [min–max] |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Halite | CPU | 147.50 | 147.63 | 147.51 | 140.04 | 147.51 [140.04–147.63] |
| Saltmill | CPU | 103.23 | 105.28 | 101.49 | 103.03 | 103.03 [101.49–105.28] |
| Vanity | CPU | 30.65 | 30.66 | 30.12 | 30.41 | 30.41 [30.12–30.66] |
| 1miner | CPU | 89.24 | 88.47 | 88.09 | 87.67 | 88.09 [87.67–88.47] |
| Halite | Metal | 319.89 | 319.99 | 320.09 | 319.04 | 319.99 [319.04–320.09] |
| Saltmill | Metal | 246.74 | 247.40 | 243.95 | 248.87 | 247.40 [243.95–248.87] |
| Vanity | Metal | 139.28 | 142.64 | 137.02 | 140.57 | 140.57 [137.02–142.64] |
| 1miner | Metal | 196.90 | 197.57 | 196.95 | 198.14 | 197.57 [196.95–198.14] |
| Halite | CPU + Metal | 435.51 | 435.88 | 436.25 | 430.12 | 435.88 [430.12–436.25] |
| Saltmill | CPU + Metal | 344.88 | 336.60 | 344.55 | 344.44 | 344.44 [336.60–344.55] |
| 1miner | OpenCL | 199.39 | 199.59 | 199.40 | 199.48 | 199.48 [199.40–199.59] |

[Run details](README.md)
