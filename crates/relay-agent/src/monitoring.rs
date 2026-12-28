//! Cached system telemetry. Sampling is shared by all requests on an agent.
use nvml_wrapper::{Nvml, enum_wrappers::device::TemperatureSensor};
use relay_protocol::management::{
    Battery, Disk, DiskActivity, Gpu, Metrics, MonitorSnapshot, Network, Temperature,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use sysinfo::{Components, CpuRefreshKind, Disks, Networks, System};

#[derive(Clone, Default)]
pub struct Monitor(Arc<Mutex<Option<Sampler>>>);

struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    nvml: Option<Nvml>,
    last_nvml_attempt: Instant,
    last: Instant,
    cached: Option<MonitorSnapshot>,
}

impl Monitor {
    /// Samples at most once per second. Blocking work should run off the async runtime.
    pub fn sample(&self) -> Result<MonitorSnapshot, String> {
        let mut state = self.0.lock().map_err(|_| "Monitor lock failed")?;
        if state.is_none() {
            let mut system = System::new();
            system.refresh_cpu_list(CpuRefreshKind::everything());
            *state = Some(Sampler {
                system,
                disks: Disks::new_with_refreshed_list(),
                networks: Networks::new_with_refreshed_list(),
                components: Components::new_with_refreshed_list(),
                nvml: Nvml::init().ok(),
                last_nvml_attempt: Instant::now(),
                last: Instant::now(),
                cached: None,
            });
        }
        let sampler = state.as_mut().ok_or("Monitor unavailable")?;
        let elapsed = sampler.last.elapsed();
        if elapsed < Duration::from_secs(1) {
            if let Some(sample) = &sampler.cached {
                return Ok(sample.clone());
            }
            std::thread::sleep(
                sysinfo::MINIMUM_CPU_UPDATE_INTERVAL
                    .max(Duration::from_millis(250))
                    .saturating_sub(elapsed),
            );
        }
        // A driver may become available after the monitor starts.
        if sampler.nvml.is_none() && sampler.last_nvml_attempt.elapsed() >= Duration::from_secs(30)
        {
            sampler.nvml = Nvml::init().ok();
            sampler.last_nvml_attempt = Instant::now();
        }
        let elapsed = sampler.last.elapsed().as_secs_f64().max(0.001);
        sampler.system.refresh_cpu_usage();
        sampler.system.refresh_cpu_frequency();
        sampler.system.refresh_memory();
        sampler.disks.refresh(true);
        sampler.networks.refresh(true);
        sampler.components.refresh(true);
        let metrics = Metrics {
            cpu_percent: sampler.system.global_cpu_usage(),
            memory_total: sampler.system.total_memory(),
            memory_used: sampler.system.used_memory(),
            swap_total: sampler.system.total_swap(),
            swap_used: sampler.system.used_swap(),
            uptime_seconds: System::uptime(),
            disks: sampler
                .disks
                .iter()
                .take(64)
                .map(|d| Disk {
                    name: d.name().to_string_lossy().chars().take(128).collect(),
                    mount: d.mount_point().display().to_string(),
                    total: d.total_space(),
                    available: d.available_space(),
                })
                .collect(),
            networks: sampler
                .networks
                .iter()
                .take(64)
                .map(|(name, n)| Network {
                    name: name.chars().take(128).collect(),
                    received_per_second: (n.received() as f64 / elapsed) as u64,
                    sent_per_second: (n.transmitted() as f64 / elapsed) as u64,
                })
                .collect(),
            temperatures: sampler
                .components
                .iter()
                .take(64)
                .filter_map(|c| {
                    c.temperature()
                        .filter(|v| v.is_finite())
                        .map(|celsius| Temperature {
                            name: c.label().chars().take(128).collect(),
                            celsius,
                        })
                })
                .collect(),
        };
        let disks = sampler
            .disks
            .iter()
            .take(64)
            .map(|d| {
                let usage = d.usage();
                DiskActivity {
                    mount: d.mount_point().display().to_string(),
                    read_per_second: (usage.total_read_bytes > 0)
                        .then_some((usage.read_bytes as f64 / elapsed) as u64),
                    write_per_second: (usage.total_written_bytes > 0)
                        .then_some((usage.written_bytes as f64 / elapsed) as u64),
                }
            })
            .collect();
        let cpus = sampler.system.cpus();
        let frequency = cpus
            .iter()
            .map(|cpu| cpu.frequency())
            .filter(|f| *f > 0)
            .collect::<Vec<_>>();
        let sample = MonitorSnapshot {
            metrics,
            cpu_model: cpus
                .first()
                .map(|cpu| cpu.brand().to_owned())
                .filter(|s| !s.is_empty()),
            cpu_frequency_mhz: (!frequency.is_empty())
                .then(|| frequency.iter().sum::<u64>() / frequency.len() as u64),
            logical_cores: cpus.len().min(u32::MAX as usize) as u32,
            physical_cores: System::physical_core_count().map(|n| n.min(u32::MAX as usize) as u32),
            operating_system: System::long_os_version(),
            disks,
            gpus: gpu_samples(sampler.nvml.as_ref()),
            batteries: batteries(),
        };
        sampler.last = Instant::now();
        sampler.cached = Some(sample.clone());
        Ok(sample)
    }
}

fn gpu_samples(nvml: Option<&Nvml>) -> Vec<Gpu> {
    let gpus: Vec<Gpu> = nvml
        .map(|nvml| {
            (0..nvml.device_count().unwrap_or(0).min(16))
                .filter_map(|index| {
                    let device = nvml.device_by_index(index).ok()?;
                    let memory = device.memory_info().ok();
                    Some(Gpu {
                        name: device
                            .name()
                            .unwrap_or_else(|_| format!("NVIDIA GPU {index}")),
                        utilization_percent: device.utilization_rates().ok().map(|u| u.gpu),
                        temperature_celsius: device.temperature(TemperatureSensor::Gpu).ok(),
                        memory_used: memory.as_ref().map(|m| m.used),
                        memory_total: memory.as_ref().map(|m| m.total),
                        power_watts: device.power_usage().ok().map(|m| m as f32 / 1000.0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    #[cfg(target_os = "linux")]
    let gpus = gpus
        .into_iter()
        .chain(sysfs_gpus(std::path::Path::new("/sys/class/drm")))
        .collect();
    gpus
}

#[cfg(target_os = "linux")]
fn sysfs_gpus(root: &std::path::Path) -> Vec<Gpu> {
    fn number(path: impl AsRef<std::path::Path>) -> Option<u64> {
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let card = name.to_str()?;
            let index = card.strip_prefix("card")?;
            if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let device = entry.path().join("device");
            let vendor = std::fs::read_to_string(device.join("vendor")).ok()?;
            let vendor = match vendor.trim() {
                "0x1002" => "AMD",
                "0x8086" => "Intel",
                _ => return None,
            };
            let id = std::fs::read_to_string(device.join("device")).ok()?;
            let mut temperature = None;
            let mut power = None;
            if let Ok(hwmons) = std::fs::read_dir(device.join("hwmon")) {
                for hwmon in hwmons.filter_map(Result::ok).take(8) {
                    let path = hwmon.path();
                    temperature = temperature.or_else(|| {
                        number(path.join("temp1_input")).and_then(|n| u32::try_from(n / 1000).ok())
                    });
                    power = power.or_else(|| {
                        number(path.join("power1_average"))
                            .or_else(|| number(path.join("power1_input")))
                    });
                }
            }
            Some(Gpu {
                name: format!(
                    "{vendor} GPU ({})",
                    id.trim().chars().take(16).collect::<String>()
                ),
                utilization_percent: number(device.join("gpu_busy_percent"))
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n <= 100),
                temperature_celsius: temperature,
                memory_used: number(device.join("mem_info_vram_used")),
                memory_total: number(device.join("mem_info_vram_total")),
                power_watts: power.map(|n| n as f32 / 1_000_000.0),
            })
        })
        .take(16)
        .collect()
}

#[cfg(windows)]
fn batteries() -> Vec<Battery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0
        || status.BatteryFlag == 255
        || status.BatteryFlag & 128 != 0
        || status.BatteryLifePercent > 100
    {
        return Vec::new();
    }
    vec![Battery {
        name: "System battery".into(),
        percent: status.BatteryLifePercent as f32,
        charging: Some(status.BatteryFlag & 8 != 0),
    }]
}

#[cfg(target_os = "linux")]
fn batteries() -> Vec<Battery> {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if std::fs::read_to_string(path.join("type")).ok()?.trim() != "Battery" {
                return None;
            }
            let percent: f32 = std::fs::read_to_string(path.join("capacity"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            if !(0.0..=100.0).contains(&percent) {
                return None;
            }
            let status = std::fs::read_to_string(path.join("status")).ok();
            Some(Battery {
                name: entry
                    .file_name()
                    .to_string_lossy()
                    .chars()
                    .take(64)
                    .collect(),
                percent,
                charging: status.map(|s| s.trim() == "Charging"),
            })
        })
        .take(16)
        .collect()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn batteries() -> Vec<Battery> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_real_system_and_reuses_recent_sample() -> Result<(), String> {
        let monitor = Monitor::default();
        let first = monitor.sample()?;
        assert!(first.metrics.memory_total > 0);
        assert!(first.logical_cores > 0);
        assert_eq!(first, monitor.sample()?);
        Ok(())
    }

    #[test]
    #[ignore = "requires an NVIDIA GPU and the NVML driver"]
    fn reads_live_nvml_gpu_counters() {
        let nvml = Nvml::init().expect("NVML must be available");
        let gpus = gpu_samples(Some(&nvml));
        eprintln!("Live NVML samples: {gpus:?}");
        assert!(!gpus.is_empty());
        assert!(
            gpus.iter()
                .any(|gpu| gpu.memory_total.is_some_and(|n| n > 0))
        );
        for gpu in gpus {
            assert!(gpu.utilization_percent.is_none_or(|n| n <= 100));
            assert!(gpu.power_watts.is_none_or(|n| n.is_finite() && n >= 0.0));
            if let (Some(used), Some(total)) = (gpu.memory_used, gpu.memory_total) {
                assert!(used <= total);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a supported GPU exposed in Linux DRM sysfs"]
    fn reads_live_sysfs_gpu_counters() {
        let gpus = sysfs_gpus(std::path::Path::new("/sys/class/drm"));
        eprintln!("Live DRM samples: {gpus:?}");
        assert!(!gpus.is_empty());
        assert!(
            gpus.iter()
                .all(|gpu| gpu.utilization_percent.is_none_or(|n| n <= 100))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_available_sysfs_gpu_counters() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let device = root.path().join("card0/device");
        std::fs::create_dir_all(device.join("hwmon/hwmon0"))?;
        for (name, value) in [
            ("vendor", "0x1002"),
            ("device", "0x1234"),
            ("gpu_busy_percent", "42"),
            ("mem_info_vram_used", "2048"),
            ("mem_info_vram_total", "4096"),
            ("hwmon/hwmon0/temp1_input", "55000"),
            ("hwmon/hwmon0/power1_average", "25000000"),
        ] {
            std::fs::write(device.join(name), value)?;
        }
        std::fs::create_dir(root.path().join("card0-DP-1"))?;
        let gpus = sysfs_gpus(root.path());
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].utilization_percent, Some(42));
        assert_eq!(gpus[0].temperature_celsius, Some(55));
        assert_eq!(gpus[0].power_watts, Some(25.0));
        Ok(())
    }
}
