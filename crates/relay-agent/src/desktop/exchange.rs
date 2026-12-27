use super::*;
use relay_clipboard::{
    Config, Direction, Format, Peer, SyncEngine, Update,
    native::{NativeActivation, NativeSession},
};
use relay_files::{
    RelPath,
    scope::{AuthorizedShare, Permissions, Shares},
    transfer::{
        Accepted, Chunk, CollisionPolicy, Kind, Manifest, OverwriteConfirmation, PreparedTransfer,
        Receiver,
    },
};
use std::path::Path;
const CLIP: u64 = 4 * 1024 * 1024;
const FILE_LIMIT: u64 = 1024 * 1024 * 1024;
const BLOCK: usize = 128 * 1024;

pub(super) fn engine(me: &str, peer: &str) -> Result<SyncEngine> {
    let mut engine = SyncEngine::new(
        me.into(),
        Config {
            direction: Direction::Both,
            formats: vec![Format::Text, Format::Image],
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
pub async fn clipboard((mut tx, mut rx): Pair, enabled: bool, me: &str, peer: &str) -> Result<()> {
    if !enabled {
        return std::future::pending().await;
    }
    let mut session =
        NativeSession::start(engine(me, peer)?, vec![], NativeActivation::confirmed())?;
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
                    }
                }
            }
        }
    }
}

fn share(root: &Path, peer: &str, read: bool) -> Result<AuthorizedShare> {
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
fn prepare(path: PathBuf, me: String, peer: String) -> Result<PreparedTransfer> {
    let info = path.symlink_metadata()?;
    if !path.is_absolute() || !info.is_file() || info.len() > FILE_LIMIT {
        return Err("Select one regular file of at most 1 GiB".into());
    }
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
pub(super) async fn upload(
    tx: &mut quinn::SendStream,
    path: PathBuf,
    me: &str,
    peer: &str,
) -> Result<String> {
    let (a, b) = (me.to_owned(), peer.to_owned());
    let offer = tokio::task::spawn_blocking(move || prepare(path, a, b)).await??;
    let size = offer.manifest.validate()?;
    if size > FILE_LIMIT || offer.manifest.items.len() != 1 {
        return Err("Single file required".into());
    }
    let accepted = Accepted::confirm(offer.manifest.id);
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
pub async fn files(
    (mut tx, mut rx): Pair,
    enabled: bool,
    mut outgoing: mpsc::Receiver<PathBuf>,
    me: &str,
    peer: &str,
    state: &Shared,
) -> Result<()> {
    if !enabled {
        return std::future::pending().await;
    }
    let root = dirs::home_dir()
        .ok_or("No home directory")?
        .join("Relay Inbox");
    std::fs::create_dir_all(&root)?;
    if !root.symlink_metadata()?.is_dir() {
        return Err("Invalid Relay Inbox".into());
    }
    let (ack, mut replies) = mpsc::channel::<String>(1);
    let (confirmed, mut receipt) = mpsc::channel::<String>(1);
    let read = async {
        let mut budget = FILE_LIMIT;
        let mut count = 0;
        loop {
            match recv::<u8>(&mut rx, 8).await? {
                1 if count < 64 => {
                    count += 1;
                    let (id, name) = download(&mut rx, &root, peer, &mut budget).await?;
                    update(state, |s| {
                        s.transfer = format!("Received {}", root.join(name).display())
                    });
                    ack.try_send(id)?;
                }
                2 => confirmed.try_send(recv(&mut rx, 64).await?)?,
                _ => return Err("Unexpected file message or session limit reached".into()),
            }
        }
    };
    let write = async {
        let mut waiting = None;
        loop {
            tokio::select! {
                Some(path)=outgoing.recv(),if waiting.is_none()=>{
                    update(state,|s|s.transfer="Sending file…".into());
                    send(&mut tx,&1u8,8).await?;
                    waiting=Some(upload(&mut tx,path,me,peer).await?);
                }
                Some(id)=replies.recv()=>{
                    send(&mut tx,&2u8,8).await?;
                    send(&mut tx,&id,64).await?;
                }
                Some(id)=receipt.recv()=>{
                    if waiting.take()!=Some(id){return Err("Unexpected transfer receipt".into())}
                    update(state,|s|s.transfer="File verified by recipient".into());
                }
            }
        }
    };
    tokio::select! {r=read=>r,r=write=>r}
}
