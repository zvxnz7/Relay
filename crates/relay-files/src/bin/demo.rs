//! All files are created inside a fresh temporary directory and removed on exit.
use relay_files::{
    RelPath, Result,
    scope::{Permissions, Shares},
    transfer::{
        Accepted, CollisionPolicy, Kind, OverwriteConfirmation, PreparedTransfer, Receiver,
    },
};
use std::{
    error::Error,
    fs::{self, File},
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

fn main() -> std::result::Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |key: &str, default: usize| -> std::result::Result<usize, Box<dyn Error>> {
        match args.iter().position(|a| a == key) {
            Some(i) => Ok(args.get(i + 1).ok_or("missing option value")?.parse()?),
            None => Ok(default),
        }
    };
    let bench = args.iter().any(|a| a == "--bench");
    let mib = value("--mib", if bench { 100 } else { 1 })?;
    let small = value("--small-files", if bench { 0 } else { 3 })?;
    let jobs = value("--jobs", 1)?;
    let files = value("--files", 1)?;
    let compress = args.iter().any(|a| a == "--compress");
    let random = args.iter().any(|a| a == "--random");
    let resume = !bench || args.iter().any(|a| a == "--resume");
    if mib > 4096
        || small > 20_000
        || !(1..=8).contains(&jobs)
        || !(1..=64).contains(&files)
        || mib == 0
    {
        return Err("invalid size or job count".into());
    }
    let bytes = if small == 0 {
        mib as u64 * 1024 * 1024
    } else {
        small as u64 * 4096
    };
    let temp = tempfile::tempdir()?;
    if fs2::available_space(temp.path())?
        < bytes.saturating_mul(3).saturating_add(256 * 1024 * 1024)
    {
        return Err("insufficient free disk space for temporary benchmark".into());
    }
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::create_dir(&source)?;
    fs::create_dir(&destination)?;
    fs::create_dir(source.join("sample"))?;
    let mut block = vec![0u8; 256 * 1024];
    let mut x = 0x1234_5678u32;
    for (i, b) in block.iter_mut().enumerate() {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *b = if random { x as u8 } else { (i % 16) as u8 };
    }
    if small > 0 {
        for i in 0..small {
            fs::write(
                source.join("sample").join(format!("{i:06}.dat")),
                &block[..4096],
            )?;
        }
    } else {
        for index in 0..files {
            let mut file =
                File::create(source.join("sample").join(format!("data-{index:03}.dat")))?;
            let mut left = bytes / files as u64 + u64::from((index as u64) < bytes % files as u64);
            while left > 0 {
                let n = left.min(block.len() as u64) as usize;
                file.write_all(&block[..n])?;
                left -= n as u64;
            }
        }
    }
    let shares = Shares::default();
    let src_id = shares.add("source".into(), &source, true)?;
    let dst_id = shares.add("destination".into(), &destination, false)?;
    let grant = Permissions {
        read: true,
        write: true,
        delete: true,
    };
    shares.grant(src_id, "demo".into(), grant)?;
    shares.grant(dst_id, "demo".into(), grant)?;
    let src = shares.open(src_id, "demo")?;
    let dst = shares.open(dst_id, "demo")?;
    if !bench {
        let page = src.list(&RelPath::new("sample")?, Default::default())?;
        println!(
            "Simulated remote listing: {} entries; ungranted device denied {}.",
            page.total,
            shares.open(src_id, "unknown").is_err()
        );
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stop_worker = stop.clone();
    let monitor = thread::spawn(move || {
        let mut system = System::new();
        let pid = Pid::from_u32(std::process::id());
        let mut cpu = 0.0f64;
        let mut count = 0;
        let mut peak = 0;
        loop {
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_cpu().with_memory(),
            );
            if let Some(p) = system.process(pid) {
                if count > 0 {
                    cpu += f64::from(p.cpu_usage());
                }
                count += 1;
                peak = peak.max(p.memory());
            }
            if stop_worker.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        (
            if count > 1 {
                cpu / (count - 1) as f64
            } else {
                0.0
            },
            peak,
        )
    });
    let mut read_time = Duration::ZERO;
    let mut hash_time = Duration::ZERO;
    if args.iter().any(|a| a == "--profile-integrity") {
        for hash in [false, true] {
            let t = Instant::now();
            let mut buffer = vec![0; 256 * 1024];
            let mut hasher = blake3::Hasher::new();
            for entry in fs::read_dir(source.join("sample"))? {
                let mut file = File::open(entry?.path())?;
                loop {
                    let n = file.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    if hash {
                        hasher.update(&buffer[..n]);
                    }
                }
            }
            if hash {
                std::hint::black_box(hasher.finalize());
                hash_time = t.elapsed();
            } else {
                read_time = t.elapsed();
            }
        }
    }
    let start = Instant::now();
    let offer = PreparedTransfer::prepare(src, "demo".into(), &[RelPath::new("sample")?])?;
    let prepare_time = start.elapsed();
    let mut receiver = Receiver::new(
        dst.clone(),
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?;
    receiver.create_directories()?;
    let indexes: Vec<_> = offer
        .manifest
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| matches!(i.kind, Kind::File { .. }))
        .map(|(i, _)| i)
        .collect();
    let accepted = Accepted::confirm(offer.manifest.id);
    let mut resume_time = Duration::ZERO;
    let mut cancel_time = Duration::ZERO;
    let progress = AtomicU64::new(0);
    if resume {
        let index = indexes[0];
        let mut file = receiver.start_file(index, None)?;
        let chunk = offer.read_chunk(index, 0, 1024, &accepted)?;
        if !chunk.data.is_empty() {
            if !bench {
                let mut corrupted = chunk.clone();
                corrupted.data[0] ^= 1;
                if !matches!(
                    file.write_chunk(&corrupted),
                    Err(relay_files::Error::Integrity)
                ) {
                    return Err("corrupted chunk was not rejected".into());
                }
                println!("Corrupted chunk rejected by integrity verification.");
            }
            file.write_chunk(&chunk)?;
        }
        let t = Instant::now();
        file.cancel()?;
        cancel_time = t.elapsed();
        if !bench {
            println!("Cancelled the test transfer and removed its partial file.");
        }
    }
    let transfer_start = Instant::now();
    thread::scope(|scope| -> Result<()> {
        let mut workers = Vec::new();
        for worker in 0..jobs {
            let offer = &offer;
            let indexes = &indexes;
            let dst = dst.clone();
            let progress = &progress;
            workers.push(scope.spawn(move || -> Result<Duration> {
                let receiver = Receiver::new(
                    dst.clone(),
                    offer.manifest.clone(),
                    RelPath::root(),
                    CollisionPolicy::Ask,
                    OverwriteConfirmation::Denied,
                )?;
                let mut resume_elapsed = Duration::ZERO;
                for &index in indexes.iter().skip(worker).step_by(jobs) {
                    let Kind::File { size, .. } = offer.manifest.items[index].kind else {
                        unreachable!()
                    };
                    let mut file = receiver.start_file(index, None)?;
                    let mut offset = 0;
                    if resume && index == indexes[0] && size > 1 {
                        let chunk = offer.read_chunk(
                            index,
                            0,
                            (size as usize / 2).clamp(1, 256 * 1024),
                            &accepted,
                        )?;
                        file.write_chunk(&chunk)?;
                        let cp = file.pause()?;
                        // Simulate a restart using only the persisted local checkpoint.
                        let cp = serde_json::from_slice::<relay_files::transfer::Checkpoint>(
                            &serde_json::to_vec(&cp)
                                .map_err(|e| relay_files::Error::Invalid(e.to_string()))?,
                        )
                        .map_err(|e| relay_files::Error::Invalid(e.to_string()))?;
                        let t = Instant::now();
                        let recovered = Receiver::new(
                            dst.clone(),
                            offer.manifest.clone(),
                            RelPath::root(),
                            CollisionPolicy::Ask,
                            OverwriteConfirmation::Denied,
                        )?;
                        file = recovered.start_file(index, Some(&cp))?;
                        resume_elapsed = t.elapsed();
                        offset = cp.offset;
                        if !bench {
                            progress.fetch_add(offset, Ordering::Relaxed);
                            println!("Resumed an interrupted file from its verified checkpoint.");
                        }
                    }
                    while offset < size {
                        let chunk = if compress {
                            offer.read_chunk_compressed(index, offset, 256 * 1024, &accepted)?
                        } else {
                            offer.read_chunk(index, offset, 256 * 1024, &accepted)?
                        };
                        file.write_chunk(&chunk)?;
                        offset += chunk.raw_len as u64;
                        if !bench {
                            let completed = progress
                                .fetch_add(chunk.raw_len as u64, Ordering::Relaxed)
                                + chunk.raw_len as u64;
                            println!("Transfer progress: {completed} of {bytes} bytes received.");
                        }
                    }
                    file.finish()?;
                }
                Ok(resume_elapsed)
            }));
        }
        for worker in workers {
            let elapsed = worker.join().map_err(|_| relay_files::Error::Cancelled)??;
            resume_time += elapsed;
        }
        Ok(())
    })?;
    let transfer_time = transfer_start.elapsed();
    stop.store(true, Ordering::Relaxed);
    let (cpu, peak) = monitor.join().map_err(|_| "monitor failed")?;
    println!("Local temporary-file benchmark, no network traffic.");
    println!(
        "Files {} | bytes {bytes} | workers {jobs} | compression {compress} | random {random}",
        indexes.len()
    );
    if !read_time.is_zero() {
        println!(
            "Read-only pass {:.3}s | read plus BLAKE3 {:.3}s",
            read_time.as_secs_f64(),
            hash_time.as_secs_f64()
        );
    }
    println!(
        "Manifest and source hashing {:.3}s | transfer and verification {:.3}s | {:.2} MB/s",
        prepare_time.as_secs_f64(),
        transfer_time.as_secs_f64(),
        bytes as f64 / 1e6 / transfer_time.as_secs_f64()
    );
    println!(
        "Process CPU {:.1}% of one core | peak RSS {:.1} MiB | cancel {:.3}ms | resume {:.3}ms",
        cpu,
        peak as f64 / (1024.0 * 1024.0),
        cancel_time.as_secs_f64() * 1000.0,
        resume_time.as_secs_f64() * 1000.0
    );
    Ok(())
}
