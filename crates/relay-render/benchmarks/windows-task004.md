# Windows Task 004 benchmark reports

Actual output from the seven sequential three-second release runs described in the [renderer README](../README.md). Each run used source monitor 1, destination monitor 0, the moving source, fullscreen presentation, D3D11VA decode, overlay and NVIDIA statistics. The 4K run scaled the 1440p source.

## h264_amf-1920-60

```text
Relay native media report | 3.014s | path=D3D11 same-device encoder=h264_amf
Capture 181 (60.05 fps), encode 181 (60.05 fps), decode 178 (59.06 fps), present 178 (59.06 fps)
Source updates 559 | drops capture-rate=378 pool=0 paced=0 codec=0 stream=1 decoder=0 source_skipped=39 capture_errors=0 discontinuities=1
Bitrate 5.146 Mbit/s | input actions 0
Capture processing: n=181 mean=0.006ms p50=0.005ms p95=0.006ms p99=0.030ms
OS source age: n=180 mean=0.102ms p50=0.053ms p95=0.091ms p99=2.780ms
Encode including conversion: n=181 mean=8.757ms p50=7.853ms p95=13.119ms p99=17.113ms
Stream queue wait: n=178 mean=0.216ms p50=0.008ms p95=0.021ms p99=6.465ms
Decode processing: n=178 mean=0.243ms p50=0.074ms p95=0.145ms p99=0.787ms
Presentation submission: n=178 mean=0.711ms p50=0.225ms p95=3.808ms p99=15.212ms
Local capture-ready to submission: n=178 mean=9.872ms p50=8.178ms p95=14.742ms p99=31.545ms
Process CPU 4.8% of one core | peak RSS 227.6 MiB
NVIDIA device-wide mean 73.2% | peak 11722 / 12282 MiB
```

## h264_amf-1920-120

```text
Relay native media report | 3.014s | path=D3D11 same-device encoder=h264_amf
Capture 261 (86.59 fps), encode 261 (86.59 fps), decode 243 (80.62 fps), present 243 (80.62 fps)
Source updates 284 | drops capture-rate=23 pool=0 paced=0 codec=0 stream=6 decoder=0 source_skipped=430 capture_errors=0 discontinuities=6
Bitrate 6.081 Mbit/s | input actions 0
Capture processing: n=261 mean=0.005ms p50=0.004ms p95=0.006ms p99=0.019ms
OS source age: n=260 mean=1.904ms p50=1.565ms p95=5.071ms p99=6.489ms
Encode including conversion: n=261 mean=11.048ms p50=10.403ms p95=19.524ms p99=23.068ms
Stream queue wait: n=243 mean=4.430ms p50=0.023ms p95=17.206ms p99=19.771ms
Decode processing: n=243 mean=0.170ms p50=0.071ms p95=0.382ms p99=0.824ms
Presentation submission: n=243 mean=8.484ms p50=8.232ms p95=17.455ms p99=20.832ms
Local capture-ready to submission: n=243 mean=24.251ms p50=23.565ms p95=40.480ms p99=49.294ms
Process CPU 4.5% of one core | peak RSS 215.8 MiB
NVIDIA device-wide mean 73.8% | peak 11722 / 12282 MiB
```

## h264_amf-2560-60

```text
Relay native media report | 3.007s | path=D3D11 same-device encoder=h264_amf
Capture 182 (60.53 fps), encode 176 (58.54 fps), decode 173 (57.54 fps), present 173 (57.54 fps)
Source updates 532 | drops capture-rate=350 pool=0 paced=6 codec=0 stream=1 decoder=0 source_skipped=47 capture_errors=0 discontinuities=1
Bitrate 7.771 Mbit/s | input actions 0
Capture processing: n=182 mean=0.006ms p50=0.005ms p95=0.006ms p99=0.011ms
OS source age: n=181 mean=0.080ms p50=0.052ms p95=0.074ms p99=2.240ms
Encode including conversion: n=176 mean=8.428ms p50=7.747ms p95=12.078ms p99=14.764ms
Stream queue wait: n=173 mean=0.118ms p50=0.008ms p95=0.013ms p99=0.022ms
Decode processing: n=173 mean=0.207ms p50=0.077ms p95=0.120ms p99=1.404ms
Presentation submission: n=173 mean=0.429ms p50=0.213ms p95=0.572ms p99=9.484ms
Local capture-ready to submission: n=173 mean=9.149ms p50=8.109ms p95=12.780ms p99=22.779ms
Process CPU 1.5% of one core | peak RSS 293.5 MiB
NVIDIA device-wide mean 72.0% | peak 11722 / 12282 MiB
```

## h264_amf-2560-120

```text
Relay native media report | 3.008s | path=D3D11 same-device encoder=h264_amf
Capture 277 (92.10 fps), encode 277 (92.10 fps), decode 274 (91.10 fps), present 274 (91.10 fps)
Source updates 310 | drops capture-rate=33 pool=0 paced=0 codec=0 stream=1 decoder=0 source_skipped=391 capture_errors=0 discontinuities=1
Bitrate 10.669 Mbit/s | input actions 0
Capture processing: n=277 mean=0.005ms p50=0.004ms p95=0.006ms p99=0.019ms
OS source age: n=276 mean=2.377ms p50=1.955ms p95=5.718ms p99=6.286ms
Encode including conversion: n=277 mean=10.372ms p50=9.477ms p95=17.477ms p99=21.057ms
Stream queue wait: n=274 mean=0.779ms p50=0.008ms p95=9.320ms p99=16.712ms
Decode processing: n=274 mean=0.132ms p50=0.073ms p95=0.105ms p99=0.560ms
Presentation submission: n=274 mean=2.949ms p50=2.460ms p95=9.360ms p99=12.411ms
Local capture-ready to submission: n=274 mean=14.260ms p50=12.661ms p95=28.591ms p99=35.469ms
Process CPU 6.7% of one core | peak RSS 298.7 MiB
NVIDIA device-wide mean 73.5% | peak 11722 / 12282 MiB
```

## h264_amf-3840-60

```text
Relay native media report | 3.015s | path=D3D11 same-device encoder=h264_amf
Capture 147 (48.76 fps), encode 147 (48.76 fps), decode 144 (47.77 fps), present 144 (47.77 fps)
Source updates 168 | drops capture-rate=21 pool=0 paced=0 codec=0 stream=1 decoder=0 source_skipped=476 capture_errors=0 discontinuities=1
Bitrate 16.023 Mbit/s | input actions 0
Capture processing: n=147 mean=0.006ms p50=0.005ms p95=0.007ms p99=0.023ms
OS source age: n=146 mean=1.190ms p50=0.071ms p95=5.852ms p99=11.902ms
Encode including conversion: n=147 mean=30.524ms p50=29.200ms p95=43.320ms p99=71.298ms
Stream queue wait: n=144 mean=2.448ms p50=0.008ms p95=18.032ms p99=40.643ms
Decode processing: n=144 mean=0.766ms p50=0.084ms p95=0.848ms p99=2.184ms
Presentation submission: n=144 mean=4.333ms p50=0.488ms p95=20.745ms p99=24.973ms
Local capture-ready to submission: n=144 mean=38.170ms p50=31.399ms p95=75.379ms p99=138.479ms
Process CPU 4.6% of one core | peak RSS 599.1 MiB
NVIDIA device-wide mean 70.5% | peak 11722 / 12282 MiB
```

## h264_nvenc-1920-60

```text
Relay native media report | 3.013s | path=CPU BGRA encoder=h264_nvenc
Capture 181 (60.07 fps), encode 181 (60.07 fps), decode 181 (60.07 fps), present 181 (60.07 fps)
Source updates 380 | drops capture-rate=199 pool=0 paced=0 codec=0 stream=0 decoder=0 source_skipped=192 capture_errors=0 discontinuities=0
Bitrate 12.014 Mbit/s | input actions 0
Capture processing: n=181 mean=5.396ms p50=4.630ms p95=9.278ms p99=11.741ms
OS source age: n=180 mean=5.754ms p50=5.003ms p95=9.528ms p99=11.802ms
Encode including conversion: n=181 mean=7.846ms p50=7.590ms p95=9.556ms p99=11.055ms
Stream queue wait: n=181 mean=0.427ms p50=0.008ms p95=0.011ms p99=19.796ms
Decode processing: n=181 mean=0.147ms p50=0.075ms p95=0.128ms p99=0.541ms
Presentation submission: n=181 mean=0.417ms p50=0.205ms p95=0.385ms p99=8.241ms
Local capture-ready to submission: n=181 mean=8.842ms p50=7.908ms p95=10.405ms p99=43.124ms
Process CPU 34.5% of one core | peak RSS 361.0 MiB
NVIDIA device-wide mean 65.8% | peak 11902 / 12282 MiB
```

## h264_nvenc-2560-60

```text
Relay native media report | 3.005s | path=CPU BGRA encoder=h264_nvenc
Capture 181 (60.23 fps), encode 181 (60.23 fps), decode 181 (60.23 fps), present 181 (60.23 fps)
Source updates 348 | drops capture-rate=167 pool=0 paced=0 codec=0 stream=0 decoder=0 source_skipped=171 capture_errors=0 discontinuities=0
Bitrate 20.078 Mbit/s | input actions 0
Capture processing: n=181 mean=5.367ms p50=4.541ms p95=9.998ms p99=13.028ms
OS source age: n=180 mean=6.027ms p50=4.930ms p95=10.825ms p99=13.085ms
Encode including conversion: n=181 mean=8.577ms p50=8.342ms p95=10.089ms p99=11.647ms
Stream queue wait: n=181 mean=0.406ms p50=0.008ms p95=0.016ms p99=18.207ms
Decode processing: n=181 mean=0.158ms p50=0.078ms p95=0.130ms p99=0.595ms
Presentation submission: n=181 mean=0.511ms p50=0.208ms p95=1.639ms p99=7.861ms
Local capture-ready to submission: n=181 mean=9.658ms p50=8.844ms p95=10.738ms p99=41.080ms
Process CPU 42.7% of one core | peak RSS 472.9 MiB
NVIDIA device-wide mean 70.6% | peak 11979 / 12282 MiB
```
