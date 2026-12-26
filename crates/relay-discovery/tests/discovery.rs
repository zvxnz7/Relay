//! mDNS loopback smoke test: advertise an agent on this machine, browse
//! for it and verify the controller-side registry picks it up with the
//! advertised (untrusted) claims intact.

use std::sync::Arc;
use std::time::{Duration, Instant};

use relay_discovery::{AdvertisedInfo, DiscoveryRegistry, DiscoveryService};

fn test_info(device_id: &str) -> AdvertisedInfo {
    AdvertisedInfo {
        device_id: device_id.to_owned(),
        name: "Loopback Test Agent".to_owned(),
        os: "linux".to_owned(),
        arch: "x86_64".to_owned(),
        protocol_version: 1,
        agent_version: "0.1.0".to_owned(),
    }
}

#[test]
fn advertise_and_browse_finds_the_agent() {
    let registry = Arc::new(DiscoveryRegistry::with_defaults());
    let browser = DiscoveryService::browse(Arc::clone(&registry)).expect("browse");

    let info = test_info("f00dbabe12345678f00dbabe12345678f00dbabe12345678f00dbabe12345678");
    let advertiser = DiscoveryService::advertise(&info, 4242).expect("advertise");

    let deadline = Instant::now() + Duration::from_secs(15);
    let device = loop {
        if let Some(found) = registry.get(&info.device_id) {
            break found;
        }
        assert!(
            Instant::now() < deadline,
            "agent was not discovered within 15 seconds"
        );
        std::thread::sleep(Duration::from_millis(100));
    };

    // The registry must carry the untrusted claims verbatim.
    assert_eq!(device.name, "Loopback Test Agent");
    assert_eq!(device.os, "linux");
    assert_eq!(device.arch, "x86_64");
    assert_eq!(device.protocol_version, 1);
    assert_eq!(device.agent_version, "0.1.0");
    assert!(!device.endpoint.is_empty());
    assert!(device.fullname.contains("_relay._udp.local."));

    advertiser.stop();
    browser.stop();
}

#[test]
fn stopping_the_advertiser_removes_the_agent() {
    let registry = Arc::new(DiscoveryRegistry::with_defaults());
    let browser = DiscoveryService::browse(Arc::clone(&registry)).expect("browse");

    let info = test_info("a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2");
    let advertiser = DiscoveryService::advertise(&info, 4243).expect("advertise");

    let deadline = Instant::now() + Duration::from_secs(15);
    while registry.get(&info.device_id).is_none() {
        assert!(
            Instant::now() < deadline,
            "agent was not discovered within 15 seconds"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // A clean stop sends a goodbye; the registry must drop the entry.
    advertiser.stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while registry.get(&info.device_id).is_some() {
        assert!(
            Instant::now() < deadline,
            "agent was not removed after a clean stop within 10 seconds"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    browser.stop();
}
