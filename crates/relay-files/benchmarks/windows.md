# Windows local transfer measurements

Release build on the Windows development environment. The processor identifier reported AMD64 Family 25 Model 97. Each row is one run using temporary directories on the same local filesystem. No network traffic was involved. Sizes below use MiB and GiB, while throughput uses decimal MB/s.

| Workload                                      | Workers | Transfer and verification |    Throughput |             Process CPU | Peak RSS |
| --------------------------------------------- | ------: | ------------------------: | ------------: | ----------------------: | -------: |
| 1,000 × 4 KiB                                 |       4 |                   2.291 s |     1.79 MB/s |                   36.2% |  9.2 MiB |
| 3,000 × 4 KiB                                 |       4 |                  11.931 s |     1.03 MB/s |                   35.5% | 11.1 MiB |
| 100 MiB, pseudo-random, 4 files               |       4 |                   0.110 s |   951.01 MB/s | below sampling interval |  8.1 MiB |
| 100 MiB, pseudo-random, compression enabled   |       4 |                   0.098 s | 1,068.87 MB/s | below sampling interval |  8.2 MiB |
| 100 MiB, compressible, resume                 |       1 |                   0.200 s |   523.42 MB/s | below sampling interval |  8.1 MiB |
| 100 MiB, compressible, compression and resume |       1 |                   0.318 s |   330.15 MB/s |                   15.6% |  8.6 MiB |
| 1 GiB, compressible, resume                   |       1 |                  19.270 s |    55.72 MB/s |                    9.7% |  8.3 MiB |

CPU percentages are relative to one core. The sampler runs every 250 ms, so short runs cannot provide a reliable CPU percentage. The benchmark includes ordered chunk checks, final hashing and file synchronization. Source preparation and hashing are timed separately. Results vary with filesystem cache and storage flushes. The 1 GiB result is especially sensitive to those effects.

The 100 MiB pseudo-random source was generated from a repeatable 256 KiB block. The compression path detects high-entropy chunks and bypasses compression. The compressible 100 MiB cases used a repeating 16-byte pattern. Enabling compression took 0.318 s versus 0.200 s in the uncompressed run. These single-run figures include ordinary timing noise.

The integrity profile measured a 0.011 s read-only pass and a 0.022 s read plus BLAKE3 pass for 100 MiB of compressible data. At 1 GiB those passes took 0.107 s and 0.231 s. Source manifest preparation took 0.228 s at 1 GiB. The 100 MiB compressible run measured cancellation at 0.325 ms and resume at 3.890 ms. The 1 GiB run measured 0.386 ms and 3.205 ms. Resume was exercised after a 256 KiB prefix, so these values do not predict the cost of resuming a much larger prefix.

Reproduce with the commands in the crate README and add `--profile-integrity` for read and hash timings. Use `--compress` to enable compression and `--resume` to measure a simulated cancellation and restart. The 100–115 MB/s Gigabit Ethernet objective remains a future network measurement.
