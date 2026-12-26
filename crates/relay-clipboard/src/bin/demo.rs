use relay_clipboard::{
    Activation, Config, Direction, Format, Peer, Representation, Snapshot, SyncEngine,
    native::{NativeActivation, NativeClipboard, NativeMonitor},
};
use std::{error::Error, time::Duration};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--native-write") {
        if !args.iter().any(|a| a == "--confirm-clipboard-write") {
            return Err("native writing requires --confirm-clipboard-write".into());
        }
        let native = NativeClipboard::open(NativeActivation::confirmed())?;
        native.write(
            &Snapshot {
                representations: vec![Representation::Text("Relay clipboard test · Zażółć".into())],
            },
            4096,
        )?;
        println!("Wrote synthetic test text to the system clipboard.");
        return Ok(());
    }
    if args.iter().any(|a| a == "--native-read") {
        let native = NativeClipboard::open(NativeActivation::confirmed())?;
        let read = native.read(
            &[Format::Text, Format::Html, Format::Rtf, Format::Image],
            8 * 1024 * 1024,
        )?;
        println!(
            "Read {} supported representations. Contents omitted.",
            read.snapshot.representations.len()
        );
        return Ok(());
    }
    if args.iter().any(|a| a == "--native-watch") {
        let monitor = NativeMonitor::start(NativeActivation::confirmed())?;
        println!("Watching clipboard notifications for 5 seconds. Contents are not read.");
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            if monitor.events.recv_timeout(left).is_ok() {
                println!("Clipboard changed.");
            }
        }
        return Ok(());
    }
    let config = Config {
        direction: Direction::Both,
        formats: vec![Format::Text, Format::Image],
        max_bytes: 4096,
        compression: true,
    };
    let peer = |id: &str| {
        (
            id.to_owned(),
            Peer {
                direction: Direction::Both,
                formats: config.formats.clone(),
                max_bytes: config.max_bytes,
                compression: config.compression,
            },
        )
    };
    let mut a = SyncEngine::new("a".into(), config.clone())?;
    let mut b = SyncEngine::new("b".into(), config.clone())?;
    let (id, p) = peer("b");
    a.set_peer(id, p)?;
    let (id, p) = peer("a");
    b.set_peer(id, p)?;
    a.activate(Activation::RemoteSession)?;
    b.activate(Activation::RemoteSession)?;
    let snapshot = Snapshot {
        representations: vec![
            Representation::Text("Zażółć gęślą jaźń".into()),
            Representation::Image {
                width: 2,
                height: 2,
                rgba: [255, 0, 0, 128].repeat(4),
            },
        ],
    };
    let update = a.local_change(&snapshot)?.remove(0).1;
    let received = b.receive("a", &update)?.ok_or("missing update")?;
    let echoes = b.local_change(&received)?.len();
    let duplicate = b.receive("a", &update)?.is_none();
    println!(
        "Synthetic text and RGBA image synchronized. Echoes {echoes}, duplicate suppressed {duplicate}."
    );
    Ok(())
}
