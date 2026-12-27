//! Demonstrate a deferred file clipboard offer using only temporary synthetic files.
use relay_clipboard::{
    Activation, Config, Direction, Format, Peer, Representation, Snapshot, SyncEngine,
};
use relay_files::{
    RelPath,
    scope::{Permissions, Shares},
    transfer::{
        Accepted, CollisionPolicy, Kind, OverwriteConfirmation, PreparedTransfer, Receiver,
    },
};
use std::{error::Error, fs};

fn demonstrate(confirm_paste: bool) -> Result<bool, Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::create_dir_all(source.join("folder"))?;
    fs::create_dir(&destination)?;
    fs::write(source.join("report.txt"), b"Synthetic report\n")?;
    fs::write(source.join("folder/żółć.txt"), b"Synthetic nested file\n")?;

    let shares = Shares::default();
    let src = shares.add("Source".into(), &source, true)?;
    let dst = shares.add("Destination".into(), &destination, false)?;
    shares.grant(
        src,
        "receiver".into(),
        Permissions {
            read: true,
            ..Default::default()
        },
    )?;
    shares.grant(
        dst,
        "sender".into(),
        Permissions {
            read: true,
            write: true,
            delete: false,
        },
    )?;
    let prepared = PreparedTransfer::prepare(
        shares.open(src, "receiver")?,
        "sender".into(),
        &[RelPath::new("report.txt")?, RelPath::new("folder")?],
    )?;

    let config = Config {
        direction: Direction::Both,
        formats: vec![Format::Files],
        max_bytes: 4096,
        compression: false,
    };
    let mut sender = SyncEngine::new("sender".into(), config.clone())?;
    let peer = Peer::from_capabilities(Direction::Both, sender.capabilities());
    let mut receiver = SyncEngine::new("receiver".into(), config)?;
    sender.set_peer("receiver".into(), peer.clone())?;
    receiver.set_peer("sender".into(), peer)?;
    sender.activate(Activation::RemoteSession)?;
    receiver.activate(Activation::RemoteSession)?;
    let update = sender
        .local_change(&Snapshot {
            representations: vec![Representation::Files(prepared.manifest.clone())],
        })?
        .remove(0)
        .1;
    let snapshot = receiver
        .receive("sender", &update)?
        .ok_or("Missing file offer")?;
    if receiver.receive("sender", &update)?.is_some() {
        return Err("Duplicate file offer was not suppressed".into());
    }
    let [Representation::Files(manifest)] = snapshot.representations.as_slice() else {
        return Err("Expected a file manifest".into());
    };
    if fs::read_dir(&destination)?.next().is_some() {
        return Err("The offer unexpectedly wrote files".into());
    }
    if !confirm_paste {
        return Ok(false);
    }

    // The host creates a receiver and requests chunks only after local paste approval.
    let mut target = Receiver::new(
        shares.open(dst, "sender")?,
        manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?;
    target.create_directories()?;
    let accepted = Accepted::confirm(manifest.id);
    for (index, item) in manifest.items.iter().enumerate() {
        let Kind::File { size, .. } = item.kind else {
            continue;
        };
        let mut file = target.start_file(index, None)?;
        let mut offset = 0;
        while offset < size {
            let chunk = prepared.read_chunk(index, offset, 4096, &accepted)?;
            file.write_chunk(&chunk)?;
            offset += chunk.raw_len as u64;
        }
        file.finish()?;
    }
    if !target.is_complete()
        || fs::read(destination.join("report.txt"))? != b"Synthetic report\n"
        || fs::read(destination.join("folder/żółć.txt"))? != b"Synthetic nested file\n"
    {
        return Err("The verified paste did not complete".into());
    }
    Ok(true)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg != "--confirm-paste") {
        return Err("Only --confirm-paste is supported".into());
    }
    if demonstrate(args.iter().any(|arg| arg == "--confirm-paste"))? {
        println!("Synthetic files were pasted and verified in a temporary directory.");
    } else {
        println!("Only a manifest was received. Pass --confirm-paste to simulate approval.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_contents_are_requested_only_after_paste() {
        assert!(!demonstrate(false).unwrap());
        assert!(demonstrate(true).unwrap());
    }
}
