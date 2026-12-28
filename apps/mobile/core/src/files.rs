//! Single-file transfers and read-only library browsing over the desktop protocol.
use crate::wire::{self, Result};
use relay_files::{
    RelPath,
    scope::{AuthorizedShare, Permissions, Shares},
    transfer::{
        Accepted, Chunk, CollisionPolicy, Kind, Manifest, OverwriteConfirmation, PreparedTransfer,
        Receiver,
    },
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const BLOCK: usize = 128 * 1024;
const LIMIT: u64 = 1024 * 1024 * 1024;
const PAGE: u64 = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
struct Batch {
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
    Declined { id: Uuid },
}

fn share(root: &Path, peer: &str, read: bool) -> Result<AuthorizedShare> {
    let shares = Shares::default();
    let id = shares.add("Mobile session".into(), root, read)?;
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

/// Validate a single portable filename before a platform picker stages any bytes.
pub(crate) fn staged_name(name: &str) -> Result<RelPath> {
    let path = RelPath::new(name)?;
    if path.is_root() || !path.parent().is_root() || name.len() > 150 {
        return Err("Select one file from the outbox".into());
    }
    Ok(path)
}

fn prepare(root: &Path, name: &str, me: &str, peer: &str) -> Result<PreparedTransfer> {
    let path = staged_name(name)?;
    let file = root.join(name);
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Select a regular file of at most 1 GiB".into());
    }
    Ok(PreparedTransfer::prepare(
        share(root, peer, true)?,
        me.into(),
        &[path],
    )?)
}

fn target(root: &Path, peer: &str, manifest: &Manifest) -> Result<(Receiver, PathBuf, u64)> {
    let size = manifest.validate()?;
    if manifest.source_device != peer || size > LIMIT || manifest.items.len() != 1 {
        return Err("Unauthorized or oversized file offer".into());
    }
    let item = &manifest.items[0];
    let name = item.path.as_str();
    if !item.path.parent().is_root() || name.len() > 150 || !matches!(item.kind, Kind::File { .. })
    {
        return Err("Invalid incoming file".into());
    }
    let name = format!("{}-{name}", manifest.id);
    let mut renamed = manifest.clone();
    renamed.items[0].path = RelPath::new(&name)?;
    let receiver = Receiver::new(
        share(root, peer, false)?,
        renamed,
        RelPath::root(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?;
    Ok((receiver, root.join(name), size))
}

async fn receive_contents(rx: &mut quinn::RecvStream, target: Receiver, size: u64) -> Result<()> {
    let mut file = target.start_file(0, None)?;
    let mut offset = 0;
    while offset < size {
        let chunk: Chunk = wire::recv(rx, BLOCK as u64 + 1024).await?;
        if chunk.compressed || chunk.raw_len == 0 || chunk.raw_len > BLOCK {
            return Err("Invalid file chunk".into());
        }
        file.write_chunk(&chunk)?;
        offset += chunk.raw_len as u64;
    }
    file.finish()?;
    Ok(())
}

pub async fn receive_files(
    mut rx: quinn::RecvStream,
    mut ack: quinn::SendStream,
    root: PathBuf,
    peer: String,
    notify: impl Fn(String) + Send + Sync,
) -> Result<()> {
    loop {
        let offer: Offer = wire::recv(&mut rx, 8192).await?;
        if offer.clipboard.is_some() {
            return Err("Clipboard file batches are not supported".into());
        }
        let id = offer.manifest.id;
        let (receiver, path, size) = target(&root, &peer, &offer.manifest)?;
        wire::send(&mut ack, &Reply::Start { id, offset: 0 }, 128).await?;
        receive_contents(&mut rx, receiver, size).await?;
        wire::send(&mut ack, &Reply::Complete { id }, 128).await?;
        notify(path.display().to_string());
    }
}

/// Owns a platform-staged copy until the transfer finishes or is canceled.
pub(crate) struct StagedFile {
    name: String,
    path: Option<PathBuf>,
}

impl StagedFile {
    pub(crate) fn new(root: &Path, name: String) -> Result<Self> {
        staged_name(&name)?;
        Ok(Self {
            path: Some(root.join(&name)),
            name,
        })
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            if let Err(error) = std::fs::remove_file(path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("Could not remove a staged mobile file: {error}");
                }
            }
        }
    }
}

fn remove_staged(staged: &mut StagedFile, notify: &impl Fn(String)) {
    if let Some(path) = staged.path.as_ref() {
        match std::fs::remove_file(path) {
            Ok(()) => staged.path = None,
            Err(error) => notify(format!("Could not remove the staged copy: {error}")),
        }
    }
}

pub(crate) async fn upload_files(
    mut tx: quinn::SendStream,
    mut ack: quinn::RecvStream,
    mut commands: tokio::sync::mpsc::Receiver<StagedFile>,
    root: PathBuf,
    me: String,
    peer: String,
    notify: impl Fn(String) + Send + Sync,
) -> Result<()> {
    while let Some(staged) = commands.recv().await {
        let (root, me, peer) = (root.clone(), me.clone(), peer.clone());
        // The blocking hash operation retains the staged copy if the session stops.
        let (mut staged, offer) = tokio::task::spawn_blocking(move || -> Result<_> {
            let offer = prepare(&root, &staged.name, &me, &peer)?;
            Ok((staged, offer))
        })
        .await??;
        let id = offer.manifest.id;
        let size = offer.manifest.validate()?;
        wire::send(
            &mut tx,
            &Offer {
                manifest: offer.manifest.clone(),
                clipboard: None,
            },
            8192,
        )
        .await?;
        match wire::recv::<Reply>(&mut ack, 128).await? {
            Reply::Start {
                id: received,
                offset,
            } if received == id && offset <= size => {
                let accepted = Accepted::confirm(id);
                let mut pos = offset;
                while pos < size {
                    let chunk = offer.read_chunk(0, pos, BLOCK, &accepted)?;
                    pos += chunk.raw_len as u64;
                    wire::send(&mut tx, &chunk, BLOCK as u64 + 1024).await?;
                }
            }
            Reply::Declined { id: received } if received == id => {
                drop(offer);
                remove_staged(&mut staged, &notify);
                notify("Transfer declined".into());
                continue;
            }
            _ => return Err("Unexpected transfer response".into()),
        }
        match wire::recv::<Reply>(&mut ack, 128).await? {
            Reply::Complete { id: received } if received == id => {
                drop(offer);
                remove_staged(&mut staged, &notify);
                notify("File sent".into());
            }
            _ => return Err("Transfer did not complete".into()),
        }
    }
    Err("File transfer stopped".into())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Summary {
    pub id: Uuid,
    pub name: String,
}
#[derive(Serialize, Deserialize)]
enum Query {
    List,
    Browse(Uuid, RelPath, usize),
    Download(Uuid, RelPath),
}
#[derive(Serialize, Deserialize)]
enum ReplyLibrary {
    Libraries(Vec<Summary>),
    Page(relay_files::scope::Page),
    Download,
    Error,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum LibraryRequest {
    List,
    Browse {
        id: Uuid,
        path: String,
        offset: usize,
    },
    Download {
        id: Uuid,
        path: String,
    },
}

pub async fn libraries(
    mut tx: quinn::SendStream,
    mut rx: quinn::RecvStream,
    mut commands: tokio::sync::mpsc::Receiver<LibraryRequest>,
    root: PathBuf,
    peer: String,
    notify: impl Fn(serde_json::Value) + Send + Sync,
) -> Result<()> {
    while let Some(command) = commands.recv().await {
        let query = match command {
            LibraryRequest::List => Query::List,
            LibraryRequest::Browse { id, path, offset } => {
                if offset > 100_000 {
                    return Err("Invalid page offset".into());
                }
                Query::Browse(id, RelPath::new(path)?, offset)
            }
            LibraryRequest::Download { id, path } => Query::Download(id, RelPath::new(path)?),
        };
        wire::send(&mut tx, &query, 8192).await?;
        let reply: ReplyLibrary = wire::recv(&mut rx, PAGE).await?;
        let event = match (&query, reply) {
            (Query::List, ReplyLibrary::Libraries(items)) => {
                serde_json::json!({"kind":"libraries","libraries":items})
            }
            (Query::Browse(..), ReplyLibrary::Page(page)) => {
                serde_json::json!({"kind":"page","page":page})
            }
            (Query::Download(..), ReplyLibrary::Download) => {
                let manifest: Manifest = wire::recv(&mut rx, 8192).await?;
                let (receiver, path, size) = target(&root, &peer, &manifest)?;
                receive_contents(&mut rx, receiver, size).await?;
                serde_json::json!({"kind":"downloaded","path":path})
            }
            (_, ReplyLibrary::Error) => {
                serde_json::json!({"kind":"libraryError","message":"Library or file unavailable"})
            }
            _ => return Err("Unexpected library response".into()),
        };
        notify(event);
    }
    Err("Library browsing stopped".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use relay_files::transfer::Item;

    #[test]
    fn staged_copies_are_removed_when_canceled() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("document.txt");
        let other = root.path().join("other.txt");
        std::fs::write(&file, b"staged").unwrap();
        std::fs::write(&other, b"unrelated").unwrap();
        let staged = StagedFile::new(root.path(), "document.txt".into()).unwrap();
        assert!(StagedFile::new(root.path(), "../other.txt".into()).is_err());
        drop(staged);
        assert!(!file.exists());
        assert!(other.exists());

        std::fs::write(&file, b"first").unwrap();
        let mut staged = StagedFile::new(root.path(), "document.txt".into()).unwrap();
        remove_staged(&mut staged, &|message| panic!("{message}"));
        std::fs::write(&file, b"replacement").unwrap();
        drop(staged);
        assert_eq!(std::fs::read(&file).unwrap(), b"replacement");
    }

    #[test]
    fn rejects_unsafe_staged_names() {
        for name in [
            "",
            ".",
            "..",
            "../secret",
            "a/b",
            r"a\b",
            "C:secret",
            "NUL.txt",
            ".relay-part-hidden",
            "trailing.",
            "trailing ",
            "a\0b",
        ] {
            assert!(staged_name(name).is_err(), "{name:?}");
        }
        assert!(staged_name(&"x".repeat(151)).is_err());
        assert!(staged_name("résumé.txt").is_ok());
    }

    #[test]
    fn incoming_targets_are_scoped_and_bound_to_the_peer() {
        let root = tempfile::tempdir().unwrap();
        let mut manifest = Manifest {
            id: Uuid::new_v4(),
            source_device: "trusted-peer".into(),
            items: vec![Item {
                path: RelPath::new("document.txt").unwrap(),
                kind: Kind::File {
                    size: 1,
                    hash: [0; 32],
                },
                modified_ms: None,
            }],
        };
        let (_, path, size) = target(root.path(), "trusted-peer", &manifest).unwrap();
        assert_eq!(
            path,
            root.path().join(format!("{}-document.txt", manifest.id))
        );
        assert_eq!(size, 1);
        assert!(target(root.path(), "another-peer", &manifest).is_err());
        manifest.items[0].path = RelPath::new("subdir/document.txt").unwrap();
        assert!(target(root.path(), "trusted-peer", &manifest).is_err());
        manifest.items[0].path = RelPath::new("document.txt").unwrap();
        manifest.items[0].kind = Kind::File {
            size: LIMIT + 1,
            hash: [0; 32],
        };
        assert!(target(root.path(), "trusted-peer", &manifest).is_err());
    }
}
