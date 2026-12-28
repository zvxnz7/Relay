use relay_files::{
    Error, RelPath,
    manager::{Limits, Priority, State, TransferManager},
    scope::{DeleteConfirmation, ListOptions, Permissions, Shares},
    transfer::{
        Accepted, CollisionPolicy, Kind, Manifest, OverwriteConfirmation, PreparedTransfer,
        Receiver, copy_within,
    },
    transport::{Message, local_channel},
};
use std::{
    fs,
    time::{Duration, Instant},
};
use tempfile::tempdir;

fn path(s: &str) -> RelPath {
    RelPath::new(s).unwrap()
}
fn setup() -> (
    tempfile::TempDir,
    Shares,
    relay_files::scope::AuthorizedShare,
    relay_files::scope::AuthorizedShare,
) {
    let temp = tempdir().unwrap();
    fs::create_dir(temp.path().join("source")).unwrap();
    fs::create_dir(temp.path().join("destination")).unwrap();
    let shares = Shares::default();
    let a = shares
        .add("source".into(), &temp.path().join("source"), false)
        .unwrap();
    let b = shares
        .add(
            "destination".into(),
            &temp.path().join("destination"),
            false,
        )
        .unwrap();
    for id in [a, b] {
        shares
            .grant(
                id,
                "peer".into(),
                Permissions {
                    read: true,
                    write: true,
                    delete: true,
                },
            )
            .unwrap();
    }
    let src = shares.open(a, "peer").unwrap();
    let dst = shares.open(b, "peer").unwrap();
    (temp, shares, src, dst)
}
#[test]
fn paths_reject_escape_and_reserved_names() {
    for s in [
        "../secret",
        "/etc/passwd",
        "C:/file",
        r"a\..\b",
        "a//b",
        "NUL.txt",
        "x.",
        ".RELAY-PART-test",
        "x\0y",
    ] {
        assert!(RelPath::new(s).is_err(), "{s:?}");
    }
    assert!(RelPath::new("Zażółć/日本語.txt").is_ok());
}
#[test]
fn verified_directory_transfer_resume_and_collision() {
    let (temp, _shares, src, dst) = setup();
    let source = temp.path().join("source");
    fs::create_dir(source.join("folder")).unwrap();
    fs::write(source.join("folder").join("żółć.txt"), vec![42; 5000]).unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("folder")]).unwrap();
    let mut receiver = Receiver::new(
        dst.clone(),
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )
    .unwrap();
    receiver.create_directories().unwrap();
    let index = offer
        .manifest
        .items
        .iter()
        .position(|i| matches!(i.kind, Kind::File { .. }))
        .unwrap();
    let accepted = Accepted::confirm(offer.manifest.id);
    let mut file = receiver.start_file(index, None).unwrap();
    let first = offer
        .read_chunk_compressed(index, 0, 2048, &accepted)
        .unwrap();
    assert!(first.compressed);
    file.write_chunk(&first).unwrap();
    let cp = file.pause().unwrap();
    let mut file = receiver.start_file(index, Some(&cp)).unwrap();
    let rest = offer.read_chunk(index, cp.offset, 4096, &accepted).unwrap();
    file.write_chunk(&rest).unwrap();
    file.finish().unwrap();
    let target = temp.path().join("destination/folder/żółć.txt");
    assert_eq!(fs::read(&target).unwrap(), vec![42; 5000]);
    assert!(receiver.is_complete());
    let another = Receiver::new(
        dst,
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )
    .unwrap();
    let mut file = another.start_file(index, None).unwrap();
    file.write_chunk(&offer.read_chunk(index, 0, 8192, &accepted).unwrap())
        .unwrap();
    assert!(matches!(file.finish(), Err(Error::Collision)));
    assert_eq!(fs::read(target).unwrap(), vec![42; 5000]);
}
#[test]
fn bad_chunks_and_revocation_do_not_write() {
    let (temp, shares, src, dst) = setup();
    fs::write(temp.path().join("source/a"), b"hello").unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    let receiver = Receiver::new(
        dst.clone(),
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )
    .unwrap();
    let mut file = receiver.start_file(0, None).unwrap();
    let mut chunk = offer
        .read_chunk(0, 0, 5, &Accepted::confirm(offer.manifest.id))
        .unwrap();
    chunk.offset = u64::MAX;
    assert!(file.write_chunk(&chunk).is_err());
    chunk.offset = 0;
    chunk.data[0] ^= 1;
    assert!(matches!(file.write_chunk(&chunk), Err(Error::Integrity)));
    shares.revoke(dst.id(), "peer").unwrap();
    assert!(matches!(file.write_chunk(&chunk), Err(Error::Denied)));
    assert!(!temp.path().join("destination/a").exists());
    file.cancel().unwrap();
}

#[test]
fn incomplete_staging_is_removed_unless_explicitly_retained() {
    let (temp, _, src, dst) = setup();
    fs::write(temp.path().join("source/a"), b"hello").unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    let receiver = Receiver::new(
        dst,
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )
    .unwrap();
    let destination = temp.path().join("destination");
    let count = || fs::read_dir(&destination).unwrap().count();
    let accepted = Accepted::confirm(offer.manifest.id);
    let chunk = offer.read_chunk(0, 0, 2, &accepted).unwrap();

    let mut file = receiver.start_file(0, None).unwrap();
    file.write_chunk(&chunk).unwrap();
    drop(file);
    assert_eq!(count(), 0);

    let mut incomplete = receiver.start_file(0, None).unwrap();
    incomplete.write_chunk(&chunk).unwrap();
    assert!(matches!(incomplete.finish(), Err(Error::Integrity)));
    assert_eq!(count(), 0);

    let mut file = receiver.start_file(0, None).unwrap();
    file.write_chunk(&chunk).unwrap();
    let checkpoint = file.checkpoint().unwrap();
    file.retain_for_resume();
    drop(file);
    assert_eq!(count(), 1);

    let mut resumed = receiver.start_file(0, Some(&checkpoint)).unwrap();
    resumed
        .write_chunk(
            &offer
                .read_chunk(0, checkpoint.offset, 5, &accepted)
                .unwrap(),
        )
        .unwrap();
    resumed.finish().unwrap();
    assert_eq!(count(), 1);
    assert_eq!(fs::read(destination.join("a")).unwrap(), b"hello");
}
#[test]
fn scoped_operations_and_no_clobber_rename() {
    let (temp, shares, src, dst) = setup();
    fs::write(temp.path().join("source/a"), b"a").unwrap();
    fs::write(temp.path().join("source/b"), b"b").unwrap();
    assert!(shares.open(src.id(), "stranger").is_err());
    assert!(src.rename(&path("a"), &path("b")).is_err());
    assert_eq!(fs::read(temp.path().join("source/b")).unwrap(), b"b");
    src.rename(&path("a"), &path("c")).unwrap();
    src.create_dir(&path("sub")).unwrap();
    src.rename(&path("c"), &path("sub/c")).unwrap();
    src.rename(&path("sub"), &path("renamed")).unwrap();
    src.rename(&path("renamed/c"), &path("c")).unwrap();
    src.delete(&path("renamed"), DeleteConfirmation::Confirmed)
        .unwrap();
    copy_within(&src, &path("c"), &path("d"), |_, _| {}).unwrap();
    assert!(
        src.delete(&path("d"), DeleteConfirmation::Declined)
            .is_err()
    );
    src.delete(&path("d"), DeleteConfirmation::Confirmed)
        .unwrap();
    let page = src
        .list(
            &RelPath::root(),
            ListOptions {
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(page.total, 2);
    shares.revoke(dst.id(), "peer").unwrap();
    assert!(dst.list(&RelPath::root(), Default::default()).is_err());
}
#[test]
fn symlinks_are_not_followed() {
    let (temp, _, src, _) = setup();
    let outside = temp.path().join("outside");
    fs::write(&outside, b"secret").unwrap();
    #[cfg(unix)]
    let link = std::os::unix::fs::symlink(&outside, temp.path().join("source/link"));
    #[cfg(windows)]
    let link = std::os::windows::fs::symlink_file(&outside, temp.path().join("source/link"));
    if link.is_err() {
        return;
    } // Windows may lack symlink privileges.
    assert!(src.metadata(&path("link")).is_err());
    assert!(PreparedTransfer::prepare(src, "device".into(), &[path("link")]).is_err());
}
#[cfg(windows)]
#[test]
fn junction_escape_is_denied() {
    let (temp, _, src, _) = setup();
    let outside = temp.path().join("outside");
    let link = temp.path().join("source/junction");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret"), b"secret").unwrap();
    junction::create(&outside, &link).unwrap();
    assert!(src.list(&path("junction"), Default::default()).is_err());
    assert!(src.metadata(&path("junction/secret")).is_err());
    assert!(src.create_dir(&path("junction/escape")).is_err());
    assert!(!outside.join("escape").exists());
    junction::delete(&link).unwrap();
}
#[test]
fn overwrite_requires_local_confirmation_and_delete_grant() {
    let (temp, shares, src, dst) = setup();
    fs::write(temp.path().join("source/a"), b"new").unwrap();
    fs::write(temp.path().join("destination/a"), b"old").unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    assert!(
        Receiver::new(
            dst.clone(),
            offer.manifest.clone(),
            RelPath::root(),
            CollisionPolicy::Overwrite,
            OverwriteConfirmation::Denied
        )
        .is_err()
    );
    shares
        .grant(
            dst.id(),
            "peer".into(),
            Permissions {
                read: true,
                write: true,
                delete: false,
            },
        )
        .unwrap();
    assert!(
        Receiver::new(
            dst,
            offer.manifest.clone(),
            RelPath::root(),
            CollisionPolicy::Overwrite,
            OverwriteConfirmation::Confirmed
        )
        .is_err()
    );
    assert_eq!(fs::read(temp.path().join("destination/a")).unwrap(), b"old");
}

#[test]
fn skip_and_rename_resolve_collisions_without_overwriting() {
    use relay_files::transfer::Finalized;
    let (temp, _, src, dst) = setup();
    fs::write(temp.path().join("source/a"), b"new").unwrap();
    fs::write(temp.path().join("destination/a"), b"old").unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    let accepted = Accepted::confirm(offer.manifest.id);
    for policy in [CollisionPolicy::Skip, CollisionPolicy::Rename] {
        let receiver = Receiver::new(
            dst.clone(),
            offer.manifest.clone(),
            RelPath::root(),
            policy,
            OverwriteConfirmation::Denied,
        )
        .unwrap();
        let mut file = receiver.start_file(0, None).unwrap();
        file.write_chunk(&offer.read_chunk(0, 0, 3, &accepted).unwrap())
            .unwrap();
        let result = file.finish().unwrap();
        assert!(receiver.is_complete());
        if policy == CollisionPolicy::Skip {
            assert_eq!(result, Finalized::Skipped);
        } else {
            assert_eq!(result, Finalized::Written(path("a (1)")));
            assert_eq!(
                fs::read(temp.path().join("destination/a (1)")).unwrap(),
                b"new"
            );
        }
        assert_eq!(fs::read(temp.path().join("destination/a")).unwrap(), b"old");
    }
}
#[test]
fn recovery_verifies_existing_and_rejects_bombs() {
    let (temp, _, src, dst) = setup();
    fs::write(temp.path().join("source/a"), vec![7; 8192]).unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    let receiver = Receiver::new(
        dst,
        offer.manifest.clone(),
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )
    .unwrap();
    let mut file = receiver.start_file(0, None).unwrap();
    let mut chunk = offer
        .read_chunk_compressed(0, 0, 8192, &Accepted::confirm(offer.manifest.id))
        .unwrap();
    chunk.raw_len = 10;
    assert!(file.write_chunk(&chunk).is_err());
    file.cancel().unwrap();
    fs::write(temp.path().join("destination/a"), b"wrong").unwrap();
    assert!(receiver.verify_existing(0).is_err());
    fs::write(temp.path().join("destination/a"), vec![7; 8192]).unwrap();
    receiver.verify_existing(0).unwrap();
    assert!(receiver.is_complete());
}
#[test]
fn manifest_limits_and_large_offsets() {
    let (temp, _, src, _) = setup();
    fs::write(temp.path().join("source/a"), b"x").unwrap();
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("a")]).unwrap();
    let mut manifest: Manifest = offer.manifest.clone();
    manifest.items[0].kind = Kind::File {
        size: 5 * 1024 * 1024 * 1024,
        hash: [0; 32],
    };
    assert_eq!(manifest.validate().unwrap(), 5 * 1024 * 1024 * 1024);
    manifest.items.push(manifest.items[0].clone());
    assert!(manifest.validate().is_err());
    assert!(
        offer
            .read_chunk(0, u64::MAX, 1, &Accepted::confirm(offer.manifest.id))
            .is_err()
    );
}

/// Exercises a real 64-bit seek without allocating several GiB of disk space.
#[test]
#[ignore = "hashes a sparse file larger than 4 GiB; run explicitly in release mode"]
fn sparse_file_reads_beyond_four_gib() {
    use std::io::{Seek, SeekFrom, Write};

    let (temp, _, src, _) = setup();
    let mut file = fs::File::create(temp.path().join("source/large.bin")).unwrap();
    #[cfg(windows)]
    {
        use std::{os::windows::io::AsRawHandle, ptr};
        use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE};
        let mut returned = 0;
        // Fail before extending the file if the filesystem cannot make it sparse.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                ptr::null(),
                0,
                ptr::null_mut(),
                0,
                &mut returned,
                ptr::null_mut(),
            )
        };
        assert_ne!(
            ok,
            0,
            "sparse files unavailable: {}",
            std::io::Error::last_os_error()
        );
    }
    let offset = (1u64 << 32) + 4096;
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(b"beyond-4GiB").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let offer = PreparedTransfer::prepare(src, "device".into(), &[path("large.bin")]).unwrap();
    let chunk = offer
        .read_chunk(0, offset, 11, &Accepted::confirm(offer.manifest.id))
        .unwrap();
    assert_eq!(chunk.offset, offset);
    assert_eq!(chunk.data, b"beyond-4GiB");
}
#[test]
fn scheduling_backpressure_and_limits() {
    let now = Instant::now();
    let mut m = TransferManager::new(
        Limits {
            active: 2,
            per_device: 1,
            bytes_per_second: Some(100),
        },
        now,
    )
    .unwrap();
    let a = m.enqueue("a".into(), Priority::Normal, 1000).unwrap();
    let b = m.enqueue("a".into(), Priority::High, 1000).unwrap();
    let c = m.enqueue("b".into(), Priority::Normal, 1000).unwrap();
    assert_eq!(m.start_next(now), Some(b));
    assert_eq!(m.start_next(now), Some(c));
    assert_eq!(m.start_next(now), None);
    assert_eq!(m.permit(b, 1000, now).unwrap(), 50);
    assert_eq!(m.permit(c, 1000, now).unwrap(), 50);
    assert_eq!(m.permit(c, 1000, now + Duration::from_secs(1)).unwrap(), 50);
    m.advance(b, 100).unwrap();
    m.transition(b, State::Paused).unwrap();
    assert_eq!(m.start_next(now), Some(a));
    m.transition(b, State::Queued).unwrap();
    let (tx, _) = local_channel(1).unwrap();
    assert!(tx.try_send(Message::Cancel { id: a }).is_err()); // receiver dropped
    let (tx, rx) = local_channel(1).unwrap();
    assert!(tx.try_send(Message::Cancel { id: a }).is_ok());
    assert!(tx.try_send(Message::Cancel { id: c }).is_err());
    drop(rx);
}

#[test]
fn low_bandwidth_still_grants_bytes_to_each_active_job() {
    let now = Instant::now();
    let mut manager = TransferManager::new(
        Limits {
            active: 2,
            per_device: 1,
            bytes_per_second: Some(1),
        },
        now,
    )
    .unwrap();
    let a = manager.enqueue("a".into(), Priority::Normal, 10).unwrap();
    let b = manager.enqueue("b".into(), Priority::Normal, 10).unwrap();
    assert!(manager.start_next(now).is_some());
    assert!(manager.start_next(now).is_some());
    assert_eq!(manager.permit(a, 1, now).unwrap(), 0);
    assert_eq!(manager.permit(b, 1, now).unwrap(), 0);
    assert_eq!(
        manager.permit(a, 1, now + Duration::from_secs(2)).unwrap(),
        1
    );
    assert_eq!(
        manager.permit(b, 1, now + Duration::from_secs(4)).unwrap(),
        1
    );
}
