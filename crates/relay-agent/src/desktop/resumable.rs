//! Bounded, resumable file exchange. A checkpoint is local to the authenticated
//! peer and is reused only for an identical name, size and BLAKE3 digest.
use super::{Result, Shared, exchange, recv, send, update};
use relay_files::{
    RelPath,
    transfer::{
        Accepted, Checkpoint, Chunk, CollisionPolicy, Kind, Manifest, OverwriteConfirmation,
        PreparedTransfer, Receiver,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tokio::sync::mpsc;
use uuid::Uuid;

const BLOCK: usize = 128 * 1024;
const LIMIT: u64 = 1024 * 1024 * 1024;
const CHECKPOINT_INTERVAL: u64 = 4 * 1024 * 1024;
const MAX_CLIPBOARD_FILES: usize = 16;
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(super) struct Intent {
    pub paths: Vec<PathBuf>,
    pub clipboard: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Batch {
    id: Uuid,
    index: usize,
    count: usize,
}
#[derive(Serialize, Deserialize)]
struct Offer {
    manifest: Manifest,
    clipboard: Option<Batch>,
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Start { id: Uuid, offset: u64 },
    Complete { id: Uuid },
}
#[derive(Serialize, Deserialize)]
struct Record {
    name: String,
    size: u64,
    hash: [u8; 32],
    checkpoint: Checkpoint,
    saved: u64,
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_secs())
}
fn record_path(root: &Path, peer: &str) -> Result<PathBuf> {
    let dir = root.join(".relay-resume");
    std::fs::create_dir_all(&dir)?;
    if !dir.symlink_metadata()?.file_type().is_dir() {
        return Err("Invalid resume directory".into());
    }
    Ok(dir.join(format!("{}.json", blake3::hash(peer.as_bytes()).to_hex())))
}
fn save(path: &Path, record: &Record) -> Result<()> {
    use std::io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing directory")?)?;
    serde_json::to_writer(&mut temp, record)?;
    temp.flush()?;
    temp.as_file().sync_data()?;
    temp.persist(path)?;
    Ok(())
}
fn load(path: &Path) -> Option<Record> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(4097)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    if now().ok()?.saturating_sub(record.saved) > MAX_AGE.as_secs()
        || record.checkpoint.index != 0
        || record.checkpoint.stage.is_nil()
        || record.checkpoint.transfer.is_nil()
    {
        return None;
    }
    Some(record)
}
fn discard(root: &Path, path: &Path, record: Option<&Record>) {
    if let Some(record) = record {
        let cp = &record.checkpoint;
        // Both components are UUIDs, never names supplied by a peer.
        let _ =
            std::fs::remove_file(root.join(format!(".relay-part-{}-0-{}", cp.transfer, cp.stage)));
    }
    let _ = std::fs::remove_file(path);
}
fn file_info(manifest: &Manifest, peer: &str) -> Result<(String, u64, [u8; 32])> {
    let size = manifest.validate()?;
    if manifest.source_device != peer || size > LIMIT || manifest.items.len() != 1 {
        return Err("Unauthorized or oversized file offer".into());
    }
    let item = &manifest.items[0];
    if !item.path.parent().is_root() || item.path.as_str().len() > 150 {
        return Err("Invalid incoming filename".into());
    }
    let Kind::File { hash, .. } = item.kind else {
        return Err("Expected a regular file".into());
    };
    Ok((item.path.as_str().to_owned(), size, hash))
}
fn receiver(
    root: &Path,
    peer: &str,
    mut manifest: Manifest,
    id: Uuid,
    name: &str,
) -> Result<Receiver> {
    manifest.id = id;
    manifest.items[0].path = RelPath::new(format!("{id}-{name}.download"))?;
    Ok(Receiver::new(
        exchange::share(root, peer, false)?,
        manifest,
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?)
}

async fn receive_one(
    rx: &mut quinn::RecvStream,
    ack: &mut quinn::SendStream,
    root: &Path,
    peer: &str,
    state: &Shared,
    offer: Offer,
    budget: &mut u64,
) -> Result<(PathBuf, Option<Batch>)> {
    let offered_id = offer.manifest.id;
    let (name, size, hash) = file_info(&offer.manifest, peer)?;
    if size > *budget {
        return Err("Session file limit exceeded".into());
    }
    let path = record_path(root, peer)?;
    let previous = load(&path);
    let matching = previous
        .as_ref()
        .filter(|r| r.name == name && r.size == size && r.hash == hash);
    let mut id = matching.map_or(offered_id, |r| r.checkpoint.transfer);
    let mut target = receiver(root, peer, offer.manifest.clone(), id, &name)?;
    let resumed = matching.and_then(|r| target.start_file(0, Some(&r.checkpoint)).ok());
    let (mut file, mut offset) = if let Some(file) = resumed {
        (file, matching.unwrap().checkpoint.offset)
    } else {
        discard(root, &path, previous.as_ref());
        id = offered_id;
        target = receiver(root, peer, offer.manifest.clone(), id, &name)?;
        (target.start_file(0, None)?, 0)
    };
    let mut record = Record {
        name: name.clone(),
        size,
        hash,
        checkpoint: file.checkpoint()?,
        saved: now()?,
    };
    save(&path, &record)?;
    send(
        ack,
        &Reply::Start {
            id: offered_id,
            offset,
        },
        128,
    )
    .await?;
    let mut saved_offset = offset;
    update(state, |s| {
        s.transfer = format!("Receiving {name} · {offset} / {size} bytes")
    });
    while offset < size {
        let mut chunk: Chunk = recv(rx, BLOCK as u64 + 1024).await?;
        if chunk.transfer != offered_id || chunk.compressed || chunk.raw_len > BLOCK {
            return Err("Invalid transfer chunk".into());
        }
        chunk.transfer = id;
        file.write_chunk(&chunk)?;
        offset += chunk.raw_len as u64;
        update(state, |s| {
            s.transfer = format!("Receiving {name} · {offset} / {size} bytes")
        });
        if offset - saved_offset >= CHECKPOINT_INTERVAL {
            record.checkpoint = file.checkpoint()?;
            record.saved = now()?;
            save(&path, &record)?;
            saved_offset = offset;
        }
    }
    file.finish()?;
    let _ = std::fs::remove_file(path);
    send(ack, &Reply::Complete { id: offered_id }, 128).await?;
    *budget -= size;
    Ok((root.join(format!("{id}-{name}.download")), offer.clipboard))
}

pub(super) async fn send_one(
    tx: &mut quinn::SendStream,
    ack: &mut quinn::RecvStream,
    offer: PreparedTransfer,
    batch: Option<Batch>,
    state: &Shared,
) -> Result<()> {
    let size = offer.manifest.validate()?;
    if size > LIMIT || offer.manifest.items.len() != 1 {
        return Err("Single file required".into());
    }
    let id = offer.manifest.id;
    let accepted = Accepted::confirm(id);
    send(
        tx,
        &Offer {
            manifest: offer.manifest.clone(),
            clipboard: batch,
        },
        16384,
    )
    .await?;
    let Reply::Start {
        id: response,
        mut offset,
    } = recv(ack, 128).await?
    else {
        return Err("Unexpected file response".into());
    };
    if response != id || offset > size {
        return Err("Invalid resume response".into());
    }
    while offset < size {
        let chunk = offer.read_chunk(0, offset, BLOCK, &accepted)?;
        offset += chunk.raw_len as u64;
        send(tx, &chunk, BLOCK as u64 + 1024).await?;
        update(state, |s| {
            s.transfer = format!("Sending {offset} / {size} bytes")
        });
    }
    if !matches!(recv(ack, 128).await?, Reply::Complete { id: response } if response == id) {
        return Err("Unexpected file receipt".into());
    }
    update(state, |s| s.transfer = "File verified by recipient".into());
    Ok(())
}

pub(super) struct Session<'a> {
    pub enabled: bool,
    pub clipboard_files: bool,
    pub me: &'a str,
    pub peer: &'a str,
    pub state: &'a Shared,
}

pub(super) async fn drive(
    (mut tx, mut rx): super::Pair,
    (mut ack_tx, mut ack_rx): super::Pair,
    outgoing: &mut mpsc::Receiver<Intent>,
    session: Session<'_>,
) -> Result<()> {
    let Session {
        enabled,
        clipboard_files,
        me,
        peer,
        state,
    } = session;
    if !enabled {
        return std::future::pending().await;
    }
    let root = exchange::inbox()?;
    let read = async {
        let mut budget = LIMIT;
        let mut count = 0usize;
        let mut batch: Option<(Uuid, usize, Vec<PathBuf>)> = None;
        loop {
            if count >= 64 {
                return Err("Session file limit reached".into());
            }
            let offer: Offer = recv(&mut rx, 16384).await?;
            if let Some(b) = &offer.clipboard
                && (!clipboard_files
                    || b.count == 0
                    || b.count > MAX_CLIPBOARD_FILES
                    || b.index >= b.count)
            {
                return Err("Clipboard file sharing is not authorized".into());
            }
            count += 1;
            let (path, clipboard) =
                receive_one(&mut rx, &mut ack_tx, &root, peer, state, offer, &mut budget).await?;
            if let Some(b) = clipboard {
                if b.index == 0 {
                    batch = Some((b.id, b.count, Vec::new()));
                }
                let Some((id, total, paths)) = batch.as_mut() else {
                    return Err("Invalid clipboard batch".into());
                };
                if *id != b.id || *total != b.count || paths.len() != b.index {
                    return Err("Invalid clipboard batch order".into());
                }
                paths.push(path);
                if paths.len() == *total {
                    let (_, _, paths) = batch.take().unwrap();
                    match relay_clipboard::native::NativeClipboard::open(
                        relay_clipboard::native::NativeActivation::confirmed(),
                    )
                    .and_then(|c| c.publish_downloaded_files(&paths))
                    {
                        Ok(()) => update(state, |s| {
                            s.transfer = "Copied verified files to clipboard".into()
                        }),
                        Err(e) => update(state, |s| {
                            s.transfer = format!("Files received, clipboard unavailable: {e}")
                        }),
                    }
                }
            } else {
                update(state, |s| {
                    s.transfer = format!("Received {}", path.display())
                });
            }
        }
    };
    let write = async {
        while let Some(intent) = outgoing.recv().await {
            if intent.paths.is_empty()
                || intent.paths.len() > MAX_CLIPBOARD_FILES
                || (intent.clipboard && !clipboard_files)
            {
                update(state, |s| s.transfer = "Invalid file selection".into());
                continue;
            }
            let batch_id = Uuid::new_v4();
            let count = intent.paths.len();
            for (index, path) in intent.paths.into_iter().enumerate() {
                update(state, |s| s.transfer = "Preparing file…".into());
                let (me, peer) = (me.to_owned(), peer.to_owned());
                let offer =
                    tokio::task::spawn_blocking(move || exchange::prepare(path, me, peer)).await?;
                let offer = match offer {
                    Ok(offer) => offer,
                    Err(e) => {
                        update(state, |s| s.transfer = format!("Cannot send file: {e}"));
                        break;
                    }
                };
                let batch = intent.clipboard.then_some(Batch {
                    id: batch_id,
                    index,
                    count,
                });
                send_one(&mut tx, &mut ack_rx, offer, batch, state).await?;
            }
        }
        Err("File queue closed".into())
    };
    tokio::select! { result = read => result, result = write => result }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resumes_verified_prefix_and_restarts_a_corrupt_checkpoint() -> Result<()> {
        for corrupt in [false, true] {
            let (mut host, mut client, sender, receiver_id) = super::super::tests::peers().await?;
            let temp = tempfile::tempdir()?;
            let inbox = temp.path().join("inbox");
            std::fs::create_dir(&inbox)?;
            let path = temp.path().join("sample.bin");
            let bytes = vec![42; BLOCK * 3];
            std::fs::write(&path, &bytes)?;
            let offer = exchange::prepare(path, sender.clone(), receiver_id)?;
            let (name, size, hash) = file_info(&offer.manifest, &sender)?;
            let old_id = Uuid::new_v4();
            let target = receiver(&inbox, &sender, offer.manifest.clone(), old_id, &name)?;
            let mut file = target.start_file(0, None)?;
            let chunk = offer.read_chunk(0, 0, BLOCK, &Accepted::confirm(offer.manifest.id))?;
            let mut chunk = chunk;
            chunk.transfer = old_id;
            file.write_chunk(&chunk)?;
            let mut checkpoint = file.pause()?;
            if corrupt {
                checkpoint.prefix_hash[0] ^= 1;
            }
            save(
                &record_path(&inbox, &sender)?,
                &Record {
                    name,
                    size,
                    hash,
                    checkpoint,
                    saved: now()?,
                },
            )?;
            let state = Shared::default();
            let read = async {
                let offer = recv(&mut client.files.1, 16384).await?;
                let mut budget = LIMIT;
                receive_one(
                    &mut client.files.1,
                    &mut client.receipts.0,
                    &inbox,
                    &sender,
                    &state,
                    offer,
                    &mut budget,
                )
                .await
            };
            let write = send_one(&mut host.files.0, &mut host.receipts.1, offer, None, &state);
            let ((), (output, _)) = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::try_join!(write, read)
            })
            .await??;
            assert_eq!(std::fs::read(output)?, bytes);
            assert!(!record_path(&inbox, &sender)?.exists());
        }
        Ok(())
    }
}
