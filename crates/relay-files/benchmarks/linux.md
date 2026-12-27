# Ubuntu local transfer measurements

Release-mode runs on zvserver used temporary directories on the same local
filesystem. These are local file I/O and verification measurements. No network
traffic was involved. Each row is one run, so filesystem cache and storage
flushes can materially affect the results.

| Workload                                      | Workers | Transfer and verification |  Throughput | Process CPU | Peak RSS |
| --------------------------------------------- | ------: | ------------------------: | ----------: | ----------: | -------: |
| 1,000 × 4 KiB                                 |       4 |                   1.395 s |   2.94 MB/s |       39.8% |  4.7 MiB |
| 3,000 × 4 KiB                                 |       4 |                   4.155 s |   2.96 MB/s |       34.1% |  7.0 MiB |
| 100 MiB, pseudo-random, 4 files               |       4 |                   0.125 s | 839.01 MB/s |       96.0% |  4.5 MiB |
| 100 MiB, pseudo-random, compression enabled   |       4 |                   0.126 s | 830.45 MB/s |       79.8% |  4.4 MiB |
| 100 MiB, compressible, resume                 |       1 |                   0.192 s | 545.66 MB/s |       40.1% |  3.8 MiB |
| 100 MiB, compressible, compression and resume |       1 |                   0.248 s | 423.55 MB/s |       40.1% |  4.1 MiB |
| 1 GiB, compressible, resume                   |       1 |                   2.087 s | 514.50 MB/s |       66.0% |  3.8 MiB |
| 2 GiB, compressible, resume                   |       1 |                   9.447 s | 227.31 MB/s |       35.7% |  3.6 MiB |

CPU percentages are relative to one core. The sampler runs every 250 ms.
The 100 MiB compressible read-only and read-plus-BLAKE3 passes took 0.011 s and
0.038 s. At 1 GiB they took 0.300 s and 0.341 s. Source manifest preparation
took 0.338 s at 1 GiB. Compression bypasses high-entropy chunks. The 100 MiB
compressible run took 0.248 s with compression and 0.192 s without it.

Cancellation took 0.020 ms at 100 MiB and 0.023 ms at 1 GiB. Resume took
3.617 ms and 5.492 ms respectively, after a 256 KiB prefix. At 2 GiB the
corresponding times were 0.019 ms and 34.398 ms. Larger checkpoints require
reading and verifying a larger prefix.

Use the commands in the crate README to reproduce these runs. The demo checks
free disk space before creating its temporary data and removes it on exit.
The 100–115 MB/s Gigabit Ethernet target remains unmeasured over a network.
