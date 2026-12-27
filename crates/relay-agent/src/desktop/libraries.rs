//! Read-only remote browsing. Only locally configured library IDs cross the wire.
use super::{Pair, Result, Shared, exchange, recv, send, update};
use relay_files::{
    RelPath,
    libraries::LibraryStore,
    scope::{ListOptions, Page},
    transfer::{Accepted, PreparedTransfer},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const PAGE_LIMIT: u64 = 2 * 1024 * 1024;
const FILE_LIMIT: u64 = 1024 * 1024 * 1024;
const CHUNK: usize = 128 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct Summary {
    pub id: Uuid,
    pub name: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    List,
    Browse {
        id: Uuid,
        path: RelPath,
        offset: usize,
    },
    Download {
        id: Uuid,
        path: RelPath,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Response {
    Libraries { libraries: Vec<Summary> },
    Page { page: Page },
    Downloaded { path: String },
}

#[derive(Serialize, Deserialize)]
enum Query {
    List,
    Browse(Uuid, RelPath, usize),
    Download(Uuid, RelPath),
}

impl From<Request> for Query {
    fn from(request: Request) -> Self {
        match request {
            Request::List => Self::List,
            Request::Browse { id, path, offset } => Self::Browse(id, path, offset),
            Request::Download { id, path } => Self::Download(id, path),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Libraries(Vec<Summary>),
    Page(Page),
    Download,
    Error,
}

pub(super) struct Command {
    pub request: Request,
    pub reply: oneshot::Sender<std::result::Result<Response, String>>,
}

fn prepare(
    directory: PathBuf,
    id: Uuid,
    path: RelPath,
    me: String,
    peer: String,
) -> Result<PreparedTransfer> {
    let share = LibraryStore::new(directory).open(id, &peer)?;
    let meta = share.metadata(&path)?;
    if meta.directory || meta.size > FILE_LIMIT {
        return Err("Select a regular file of at most 1 GiB".into());
    }
    Ok(PreparedTransfer::prepare(share, me, &[path])?)
}

async fn serve(
    (mut tx, mut rx): Pair,
    directory: Option<PathBuf>,
    me: &str,
    peer: &str,
    state: &Shared,
) -> Result<()> {
    loop {
        let query: Query = recv(&mut rx, 8192).await?;
        let Some(directory) = directory.as_ref() else {
            send(&mut tx, &Reply::Error, PAGE_LIMIT).await?;
            continue;
        };
        match query {
            Query::List => {
                let result = LibraryStore::new(directory.clone()).list();
                let reply = match result {
                    Ok(items) => Reply::Libraries(
                        items
                            .into_iter()
                            .map(|l| Summary {
                                id: l.id,
                                name: l.name,
                            })
                            .collect(),
                    ),
                    Err(_) => Reply::Error,
                };
                send(&mut tx, &reply, PAGE_LIMIT).await?;
            }
            Query::Browse(id, path, offset) => {
                let dir = directory.clone();
                let peer = peer.to_owned();
                let page = tokio::task::spawn_blocking(move || {
                    if offset > 100_000 {
                        return Err("Invalid offset".into());
                    }
                    let share = LibraryStore::new(dir).open(id, &peer)?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(share.list(
                        &path,
                        ListOptions {
                            offset,
                            ..Default::default()
                        },
                    )?)
                })
                .await?;
                let reply = page.map_or(Reply::Error, Reply::Page);
                send(&mut tx, &reply, PAGE_LIMIT).await?;
            }
            Query::Download(id, path) => {
                let dir = directory.clone();
                let (me, peer) = (me.to_owned(), peer.to_owned());
                let offer =
                    tokio::task::spawn_blocking(move || prepare(dir, id, path, me, peer)).await?;
                let Ok(offer) = offer else {
                    send(&mut tx, &Reply::Error, PAGE_LIMIT).await?;
                    continue;
                };
                send(&mut tx, &Reply::Download, PAGE_LIMIT).await?;
                send(&mut tx, &offer.manifest, 8192).await?;
                let size = offer.manifest.validate()?;
                let accepted = Accepted::confirm(offer.manifest.id);
                let mut offset = 0;
                while offset < size {
                    // Removing a library locally revokes subsequent chunks.
                    if !LibraryStore::new(directory.clone())
                        .list()?
                        .iter()
                        .any(|l| l.id == id)
                    {
                        return Err("Library access was revoked".into());
                    }
                    let chunk = offer.read_chunk(0, offset, CHUNK, &accepted)?;
                    offset += chunk.raw_len as u64;
                    send(&mut tx, &chunk, CHUNK as u64 + 1024).await?;
                    update(state, |s| {
                        s.transfer = format!("Sharing {offset} / {size} bytes")
                    });
                }
            }
        }
    }
}

async fn request(
    (tx, rx): &mut Pair,
    query: Request,
    peer: &str,
    state: &Shared,
) -> Result<std::result::Result<Response, String>> {
    let query: Query = query.into();
    send(tx, &query, 8192).await?;
    let reply: Reply = recv(rx, PAGE_LIMIT).await?;
    Ok(match (query, reply) {
        (_, Reply::Error) => Err("Library or file is unavailable".into()),
        (Query::List, Reply::Libraries(libraries)) => Ok(Response::Libraries { libraries }),
        (Query::Browse(..), Reply::Page(page)) => Ok(Response::Page { page }),
        (Query::Download(..), Reply::Download) => {
            let root = exchange::inbox()?;
            let mut budget = FILE_LIMIT;
            update(state, |s| s.transfer = "Downloading library file…".into());
            let (_, name) = exchange::download(rx, &root, peer, &mut budget).await?;
            let path = root.join(name).display().to_string();
            update(state, |s| s.transfer = format!("Received {path}"));
            Ok(Response::Downloaded { path })
        }
        _ => return Err("Unexpected library response".into()),
    })
}

pub(super) struct Service<'a> {
    pub host: bool,
    pub directory: Option<PathBuf>,
    pub me: &'a str,
    pub peer: &'a str,
    pub state: &'a Shared,
}

pub(super) async fn drive(
    pair: Pair,
    enabled: bool,
    commands: &mut mpsc::Receiver<Command>,
    service: Service<'_>,
) -> Result<()> {
    let Service {
        host,
        directory,
        me,
        peer,
        state,
    } = service;
    if !enabled {
        return std::future::pending().await;
    }
    if host {
        return serve(pair, directory, me, peer, state).await;
    }
    let mut pair = pair;
    while let Some(command) = commands.recv().await {
        match request(&mut pair, command.request, peer, state).await {
            Ok(reply) => {
                let _ = command.reply.send(reply);
            }
            Err(error) => {
                let _ = command.reply.send(Err(error.to_string()));
                return Err(error);
            }
        }
    }
    Err("Library request channel closed".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn browse_and_download_only_explicitly_shared_files() -> Result<()> {
        let (host, mut client, host_id, client_id) = super::super::tests::peers().await?;
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("shared");
        std::fs::create_dir(&root)?;
        std::fs::write(root.join("hello.txt"), b"hello")?;
        let directory = temp.path().join("config");
        let store = LibraryStore::new(directory.clone());
        let library = store.add("Documents".into(), &root)?;
        let id = library.id;
        let server = tokio::spawn(async move {
            let state = Shared::default();
            serve(host.library, Some(directory), &host_id, &client_id, &state).await
        });
        let state = Shared::default();
        let result = request(&mut client.library, Request::List, "peer", &state).await??;
        assert!(matches!(result, Response::Libraries { libraries } if libraries.len() == 1));
        let page = request(
            &mut client.library,
            Request::Browse {
                id,
                path: RelPath::root(),
                offset: 0,
            },
            "peer",
            &state,
        )
        .await??;
        assert!(matches!(page, Response::Page { page } if page.total == 1));
        send(
            &mut client.library.0,
            &Query::Download(id, RelPath::new("hello.txt")?),
            8192,
        )
        .await?;
        assert!(matches!(
            recv::<Reply>(&mut client.library.1, PAGE_LIMIT).await?,
            Reply::Download
        ));
        let manifest: relay_files::transfer::Manifest = recv(&mut client.library.1, 8192).await?;
        assert_eq!(manifest.items.len(), 1);
        let chunk: relay_files::transfer::Chunk =
            recv(&mut client.library.1, CHUNK as u64 + 1024).await?;
        assert_eq!(chunk.data, b"hello");
        store.remove(id)?;
        assert!(
            request(
                &mut client.library,
                Request::Browse {
                    id,
                    path: RelPath::root(),
                    offset: 0
                },
                "peer",
                &state
            )
            .await?
            .is_err()
        );
        server.abort();
        Ok(())
    }

    #[test]
    fn download_preparation_rejects_directories_and_unshared_ids() {
        let dir = tempfile::tempdir().unwrap();
        let store = LibraryStore::new(dir.path().join("config"));
        let root = dir.path().join("root");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(root.join("folder")).unwrap();
        let library = store.add("Shared".into(), &root).unwrap();
        assert!(
            prepare(
                dir.path().join("config"),
                library.id,
                RelPath::new("folder").unwrap(),
                "host".into(),
                "peer".into()
            )
            .is_err()
        );
        assert!(
            prepare(
                dir.path().join("config"),
                Uuid::nil(),
                RelPath::new("secret").unwrap(),
                "host".into(),
                "peer".into()
            )
            .is_err()
        );
        assert!(RelPath::new("../secret").is_err());
    }
}
