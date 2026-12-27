use super::resumable;
use super::*;
use relay_clipboard::{
    Config, Direction, Format, Peer, SyncEngine, Update,
    native::{NativeActivation, NativeSession},
};
use relay_files::{
    RelPath,
    scope::{AuthorizedShare, Permissions, Shares},
    transfer::{
        Chunk, CollisionPolicy, Kind, Manifest, OverwriteConfirmation, PreparedTransfer, Receiver,
    },
};
use std::path::Path;
const CLIP: u64 = 4 * 1024 * 1024;
const FILE_LIMIT: u64 = 1024 * 1024 * 1024;
const BLOCK: usize = 128 * 1024;

#[cfg(test)]
pub(super) fn engine(me: &str, peer: &str) -> Result<SyncEngine> {
    engine_with_files(me, peer, false)
}

fn engine_with_files(me: &str, peer: &str, files: bool) -> Result<SyncEngine> {
    let mut formats = vec![Format::Text, Format::Image];
    if files {
        formats.push(Format::Files);
    }
    let mut engine = SyncEngine::new(
        me.into(),
        Config {
            direction: Direction::Both,
            formats,
            max_bytes: CLIP as usize,
            compression: true,
        },
    )?;
    engine.set_peer(
        peer.into(),
        Peer::from_capabilities(Direction::Both, engine.capabilities()),
    )?;
    Ok(engine)
}
pub async fn clipboard(
    (mut tx, mut rx): Pair,
    enabled: bool,
    files: bool,
    outgoing: mpsc::Sender<resumable::Intent>,
    me: &str,
    peer: &str,
    state: &Shared,
) -> Result<()> {
    if !enabled {
        return std::future::pending().await;
    }
    let mut session = NativeSession::start(
        engine_with_files(me, peer, files)?,
        vec![],
        NativeActivation::confirmed(),
    )?;
    let mut tick = tokio::time::interval(Duration::from_millis(80));
    loop {
        let incoming = recv::<Update>(&mut rx, CLIP + 4096);
        tokio::pin!(incoming);
        loop {
            tokio::select! {
                update=&mut incoming=>{session.receive(peer,&update?)?;break;}
                _=tick.tick()=>{
                    if let Some(change)=session.poll(Duration::ZERO)?{
                        for (_,update) in change.updates{send(&mut tx,&update,CLIP+4096).await?;}
                        if files && !change.local_files.is_empty() {
                            // Never echo files published by Relay back to another session.
                            let root = inbox()?.canonicalize()?;
                            let paths = change.local_files;
                            let valid = paths.len() <= MAX_FILE_SELECTION && paths.iter().all(|p| {
                                p.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= FILE_LIMIT)
                                    && p.canonicalize().is_ok_and(|p| !p.starts_with(&root))
                            });
                            if valid {
                                if let Err(e) = outgoing.try_send(resumable::Intent { paths, clipboard: true }) {
                                    update(state, |s| s.transfer = format!("Clipboard files could not be queued: {e}"));
                                }
                            } else {
                                update(state, |s| s.transfer = "Clipboard files must be up to 16 regular files outside Relay Inbox".into());
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn share(root: &Path, peer: &str, read: bool) -> Result<AuthorizedShare> {
    let shares = Shares::default();
    let id = shares.add("Session".into(), root, read)?;
    shares.grant(
        id,
        peer.into(),
        Permissions {
            read: true,
            write: !read,
            delete: false,
        },
    )?;
    Ok(shares.open(id, peer)?)
}
pub(super) fn validate_source(path: &Path) -> Result<u64> {
    if !path.is_absolute() {
        return Err("Select an absolute file path".into());
    }
    let info = path.symlink_metadata()?;
    if !info.is_file() || info.len() > FILE_LIMIT {
        return Err("Select one regular file of at most 1 GiB".into());
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name")?;
    if name.len() > 150 {
        return Err("File name exceeds the 150-byte transfer limit".into());
    }
    RelPath::new(name)?;
    Ok(info.len())
}

pub(super) fn prepare(path: PathBuf, me: String, peer: String) -> Result<PreparedTransfer> {
    validate_source(&path)?;
    let root = path.parent().ok_or("Missing source folder")?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name")?;
    Ok(PreparedTransfer::prepare(
        share(root, &peer, true)?,
        me,
        &[RelPath::new(name)?],
    )?)
}

#[cfg(test)]
pub(super) async fn upload(
    tx: &mut quinn::SendStream,
    path: PathBuf,
    me: &str,
    peer: &str,
) -> Result<String> {
    let (a, b) = (me.to_owned(), peer.to_owned());
    let offer = tokio::task::spawn_blocking(move || prepare(path, a, b)).await??;
    send_prepared(tx, offer).await
}

#[cfg(test)]
pub(super) async fn send_prepared(
    tx: &mut quinn::SendStream,
    offer: PreparedTransfer,
) -> Result<String> {
    let size = offer.manifest.validate()?;
    if size > FILE_LIMIT || offer.manifest.items.len() != 1 {
        return Err("Single file required".into());
    }
    let accepted = relay_files::transfer::Accepted::confirm(offer.manifest.id);
    send(tx, &offer.manifest, 8192).await?;
    let mut offset = 0;
    while offset < size {
        let chunk = offer.read_chunk(0, offset, BLOCK, &accepted)?;
        offset += chunk.raw_len as u64;
        send(tx, &chunk, BLOCK as u64 + 1024).await?;
    }
    Ok(offer.manifest.id.to_string())
}
pub(super) async fn download(
    rx: &mut quinn::RecvStream,
    root: &Path,
    peer: &str,
    remaining: &mut u64,
) -> Result<(String, String)> {
    let mut manifest: Manifest = recv(rx, 8192).await?;
    let size = manifest.validate()?;
    if manifest.source_device != peer
        || size > *remaining
        || manifest.items.len() != 1
        || !matches!(manifest.items[0].kind, Kind::File { .. })
    {
        return Err("Unauthorized or oversized file offer".into());
    }
    let item = &mut manifest.items[0];
    if !item.path.parent().is_root() || item.path.as_str().len() > 150 {
        return Err("Invalid incoming filename".into());
    }
    let name = format!("{}-{}.download", manifest.id, item.path.as_str());
    item.path = RelPath::new(&name)?;
    let id = manifest.id.to_string();
    let receiver = Receiver::new(
        share(root, peer, false)?,
        manifest,
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?;
    let mut file = receiver.start_file(0, None)?;
    let mut offset = 0;
    while offset < size {
        let chunk: Chunk = recv(rx, BLOCK as u64 + 1024).await?;
        if chunk.compressed || chunk.raw_len > BLOCK {
            return Err("Invalid transfer chunk".into());
        }
        file.write_chunk(&chunk)?;
        offset += chunk.raw_len as u64;
    }
    file.finish()?;
    *remaining -= size;
    Ok((id, name))
}
pub(super) fn inbox() -> Result<PathBuf> {
    let root = dirs::home_dir()
        .ok_or("No home directory")?
        .join("Relay Inbox");
    std::fs::create_dir_all(&root)?;
    if !root.symlink_metadata()?.is_dir() {
        return Err("Invalid Relay Inbox".into());
    }
    Ok(root)
}

#[cfg(test)]
mod source_tests {
    use super::*;

    #[test]
    fn validates_local_selection_before_transfer() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("żółć.txt");
        std::fs::write(&file, b"sample")?;
        assert_eq!(validate_source(&file)?, 6);
        assert!(validate_source(temp.path()).is_err());
        assert!(validate_source(Path::new("relative.txt")).is_err());
        let long = temp.path().join(format!("{}.txt", "é".repeat(80)));
        std::fs::write(&long, b"sample")?;
        assert!(validate_source(&long).is_err());
        Ok(())
    }
}
