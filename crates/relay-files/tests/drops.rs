use relay_files::{
    Error, RelPath,
    drops::{AcceptedDrop, DropApproval, DropEvent, DropOptions},
    scope::{Permissions, Shares},
    transfer::{CollisionPolicy, PreparedTransfer},
    transport::{DropOffer, DropTarget},
};
use std::{cell::Cell, fs};

fn path(value: &str) -> RelPath {
    RelPath::new(value).unwrap()
}

#[test]
fn routes_between_panels_only_after_local_approval() {
    let temp = tempfile::tempdir().unwrap();
    let shares = Shares::default();
    let mut ids = Vec::new();
    for name in ["local", "remote-a", "remote-b"] {
        let dir = temp.path().join(name);
        fs::create_dir(&dir).unwrap();
        let id = shares.add(name.into(), &dir, false).unwrap();
        for source in ["local", "remote-a", "remote-b"] {
            shares
                .grant(
                    id,
                    source.into(),
                    Permissions {
                        read: true,
                        write: true,
                        delete: false,
                    },
                )
                .unwrap();
        }
        ids.push(id);
    }
    fs::create_dir(temp.path().join("remote-a/folder")).unwrap();
    fs::write(temp.path().join("remote-a/folder/żółć.txt"), b"content").unwrap();
    let source = PreparedTransfer::prepare(
        shares.open(ids[1], "local").unwrap(),
        "remote-a".into(),
        &[path("folder")],
    )
    .unwrap();
    let offer = DropOffer {
        manifest: source.manifest.clone(),
        target: DropTarget {
            device: "remote-b".into(),
            share: ids[2],
            directory: RelPath::root(),
        },
    };
    let accept = |source_id, dest_id, share, approval| {
        AcceptedDrop::accept(
            offer.clone(),
            source_id,
            dest_id,
            shares.open(ids[share], source_id).unwrap(),
            approval,
            DropOptions::default(),
        )
    };
    assert!(matches!(
        accept("remote-a", "remote-b", 2, DropApproval::Declined),
        Err(Error::Denied)
    ));
    assert!(matches!(
        accept("remote-a", "local", 2, DropApproval::Confirmed),
        Err(Error::Denied)
    ));
    assert!(matches!(
        accept("remote-a", "remote-b", 0, DropApproval::Confirmed),
        Err(Error::Denied)
    ));
    assert!(matches!(
        accept("local", "remote-b", 2, DropApproval::Confirmed),
        Err(Error::Denied)
    ));
    assert!(!temp.path().join("remote-b/folder").exists());
    let approved = accept("remote-a", "remote-b", 2, DropApproval::Confirmed).unwrap();
    let mut progress = Vec::new();
    approved
        .bridge(
            &source,
            3,
            || false,
            |event| {
                if let DropEvent::Progress { bytes, total } = event {
                    progress.push((bytes, total));
                }
            },
        )
        .unwrap();
    assert_eq!(progress.last(), Some(&(7, 7)));
    assert_eq!(
        fs::read(temp.path().join("remote-b/folder/żółć.txt")).unwrap(),
        b"content"
    );
}

#[test]
fn cancellation_and_revocation_stop_drops() {
    let temp = tempfile::tempdir().unwrap();
    let shares = Shares::default();
    let src_dir = temp.path().join("src");
    let dst_dir = temp.path().join("dst");
    fs::create_dir(&src_dir).unwrap();
    fs::create_dir(&dst_dir).unwrap();
    fs::write(src_dir.join("file"), b"abcdefgh").unwrap();
    let src = shares.add("src".into(), &src_dir, true).unwrap();
    let dst = shares.add("dst".into(), &dst_dir, false).unwrap();
    shares
        .grant(
            src,
            "controller".into(),
            Permissions {
                read: true,
                ..Default::default()
            },
        )
        .unwrap();
    shares
        .grant(
            dst,
            "source".into(),
            Permissions {
                read: true,
                write: true,
                delete: false,
            },
        )
        .unwrap();
    let source = PreparedTransfer::prepare(
        shares.open(src, "controller").unwrap(),
        "source".into(),
        &[path("file")],
    )
    .unwrap();
    let offer = DropOffer {
        manifest: source.manifest.clone(),
        target: DropTarget {
            device: "destination".into(),
            share: dst,
            directory: RelPath::root(),
        },
    };
    let accept = || {
        AcceptedDrop::accept(
            offer.clone(),
            "source",
            "destination",
            shares.open(dst, "source").unwrap(),
            DropApproval::Confirmed,
            DropOptions::default(),
        )
        .unwrap()
    };
    let stop = Cell::new(false);
    assert!(matches!(
        accept().bridge(&source, 2, || stop.get(), |_| stop.set(true)),
        Err(Error::Cancelled)
    ));
    assert!(!dst_dir.join("file").exists());
    let approved = accept();
    let revoked = Cell::new(false);
    assert!(matches!(
        approved.bridge(
            &source,
            2,
            || false,
            |_| {
                if !revoked.replace(true) {
                    shares.revoke(dst, "source").unwrap();
                }
            }
        ),
        Err(Error::Denied)
    ));
    assert!(!dst_dir.join("file").exists());
}

#[test]
fn rejects_mismatched_manifests_and_invalid_options() {
    let temp = tempfile::tempdir().unwrap();
    let shares = Shares::default();
    let id = shares.add("share".into(), temp.path(), false).unwrap();
    shares
        .grant(
            id,
            "source".into(),
            Permissions {
                read: true,
                write: true,
                delete: false,
            },
        )
        .unwrap();
    fs::write(temp.path().join("file"), b"data").unwrap();
    let source = PreparedTransfer::prepare(
        shares.open(id, "source").unwrap(),
        "source".into(),
        &[path("file")],
    )
    .unwrap();
    let mut offer = DropOffer {
        manifest: source.manifest.clone(),
        target: DropTarget {
            device: "dest".into(),
            share: id,
            directory: RelPath::root(),
        },
    };
    offer.manifest.items[0].modified_ms = Some(42);
    let approved = AcceptedDrop::accept(
        offer.clone(),
        "source",
        "dest",
        shares.open(id, "source").unwrap(),
        DropApproval::Confirmed,
        DropOptions::default(),
    )
    .unwrap();
    assert!(matches!(
        approved.bridge(&source, 4, || false, |_| {}),
        Err(Error::Invalid(_))
    ));
    let options = DropOptions {
        collision: CollisionPolicy::Overwrite,
        ..Default::default()
    };
    assert!(matches!(
        AcceptedDrop::accept(
            offer,
            "source",
            "dest",
            shares.open(id, "source").unwrap(),
            DropApproval::Confirmed,
            options
        ),
        Err(Error::Denied)
    ));
}
