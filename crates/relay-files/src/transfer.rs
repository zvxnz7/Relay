//! Streaming, verified transfers. Callers authenticate peers before constructing a share.
use crate::{
    Error, RelPath, Result,
    scope::{AuthorizedShare, Operation},
};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{File, OpenOptions};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

pub const MAX_CHUNK: usize = 4 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 100_000;
pub const MAX_TOTAL: u64 = 1 << 40;
/// Adapt chunk size to observed round-trip or processing time within fixed bounds.
pub struct ChunkTuner {
    size: usize,
    target: std::time::Duration,
}
impl ChunkTuner {
    pub fn new(target: std::time::Duration) -> Result<Self> {
        if target.is_zero() {
            return Err(Error::Invalid("zero chunk target".into()));
        }
        Ok(Self {
            size: 256 * 1024,
            target,
        })
    }
    pub fn size(&self) -> usize {
        self.size
    }
    pub fn observe(&mut self, elapsed: std::time::Duration) {
        if elapsed > self.target.saturating_mul(2) {
            self.size = (self.size / 2).max(16 * 1024);
        } else if elapsed < self.target / 2 {
            self.size = self.size.saturating_mul(2).min(MAX_CHUNK);
        }
    }
}
#[derive(Clone, Copy)]
pub struct TransferLimits {
    pub max_bytes: u64,
    pub max_entries: usize,
}
impl Default for TransferLimits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_TOTAL,
            max_entries: MAX_ENTRIES,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Directory,
    File { size: u64, hash: [u8; 32] },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub path: RelPath,
    pub kind: Kind,
    pub modified_ms: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: Uuid,
    pub source_device: String,
    pub items: Vec<Item>,
}
impl Manifest {
    pub fn validate(&self) -> Result<u64> {
        if self.id.is_nil()
            || self.source_device.is_empty()
            || self.source_device.len() > 256
            || self.items.is_empty()
            || self.items.len() > MAX_ENTRIES
        {
            return Err(Error::Invalid(
                "invalid manifest header or item count".into(),
            ));
        }
        let mut paths = HashMap::new();
        let mut total = 0u64;
        for item in &self.items {
            if item.path.is_root() {
                return Err(Error::Invalid("empty manifest path".into()));
            }
            let key = item.path.as_str().to_lowercase();
            if paths
                .insert(key, matches!(item.kind, Kind::Directory))
                .is_some()
            {
                return Err(Error::Invalid("duplicate manifest path".into()));
            }
            if let Kind::File { size, .. } = item.kind {
                total = total
                    .checked_add(size)
                    .ok_or(Error::Limit("manifest size"))?;
                if total > MAX_TOTAL {
                    return Err(Error::Limit("manifest size"));
                }
            }
        }
        for item in &self.items {
            let parent = item.path.parent();
            if !parent.is_root() && paths.get(&parent.as_str().to_lowercase()) != Some(&true) {
                return Err(Error::Invalid("missing directory in manifest".into()));
            }
        }
        Ok(total)
    }
}

/// A prepared offer retains only paths and hashes. File data is read on demand after acceptance.
pub struct PreparedTransfer {
    pub manifest: Manifest,
    share: AuthorizedShare,
    sources: Vec<RelPath>,
}
impl PreparedTransfer {
    pub fn prepare(share: AuthorizedShare, device: String, selected: &[RelPath]) -> Result<Self> {
        share.check(Operation::Read)?;
        if selected.is_empty() || selected.len() > MAX_ENTRIES {
            return Err(Error::Limit("selection"));
        }
        let mut items = Vec::new();
        let mut sources = Vec::new();
        let mut stack = Vec::new();
        for path in selected.iter().rev() {
            let name = path.as_str().rsplit('/').next().unwrap_or("");
            if name.is_empty() {
                return Err(Error::Invalid("select a file or directory".into()));
            }
            stack.push((path.clone(), RelPath::new(name)?));
        }
        while let Some((source, dest)) = stack.pop() {
            if items.len() >= MAX_ENTRIES {
                return Err(Error::Limit("manifest entries"));
            }
            let meta = share.metadata(&source)?;
            let kind = if meta.directory {
                let mut offset = 0;
                loop {
                    let page = share.list(
                        &source,
                        crate::scope::ListOptions {
                            offset,
                            limit: 256,
                            hidden: true,
                            ..Default::default()
                        },
                    )?;
                    let count = page.entries.len();
                    for child in page.entries.into_iter().rev() {
                        let name = child.path.as_str().rsplit('/').next().unwrap();
                        let destination = dest.join(name)?;
                        stack.push((child.path, destination));
                        if stack.len() + items.len() > MAX_ENTRIES {
                            return Err(Error::Limit("manifest entries"));
                        }
                    }
                    offset += count;
                    if offset >= page.total || count == 0 {
                        break;
                    }
                }
                Kind::Directory
            } else {
                let mut file = share.open_read(&source)?;
                let size = file.metadata()?.len();
                if size > MAX_TOTAL {
                    return Err(Error::Limit("file size"));
                }
                let mut hasher = blake3::Hasher::new();
                let mut buffer = vec![0; 256 * 1024];
                let mut remaining = size;
                while remaining > 0 {
                    share.check(Operation::Read)?;
                    let limit = remaining.min(buffer.len() as u64) as usize;
                    let n = file.read(&mut buffer[..limit])?;
                    if n == 0 {
                        return Err(Error::Integrity);
                    }
                    hasher.update(&buffer[..n]);
                    remaining -= n as u64;
                }
                if file.metadata()?.len() != size {
                    return Err(Error::Integrity);
                }
                Kind::File {
                    size,
                    hash: *hasher.finalize().as_bytes(),
                }
            };
            items.push(Item {
                path: dest,
                kind,
                modified_ms: meta.modified_ms,
            });
            sources.push(source);
        }
        let manifest = Manifest {
            id: Uuid::new_v4(),
            source_device: device,
            items,
        };
        manifest.validate()?;
        Ok(Self {
            manifest,
            share,
            sources,
        })
    }
    /// Call only after explicit acceptance. Offset arithmetic is always 64-bit.
    pub fn read_chunk(
        &self,
        index: usize,
        offset: u64,
        length: usize,
        accepted: &Accepted,
    ) -> Result<Chunk> {
        if accepted.id != self.manifest.id {
            return Err(Error::Denied);
        }
        if length == 0 || length > MAX_CHUNK {
            return Err(Error::Limit("chunk size"));
        }
        let item = self
            .manifest
            .items
            .get(index)
            .ok_or_else(|| Error::Invalid("file index".into()))?;
        let Kind::File { size, .. } = item.kind else {
            return Err(Error::Invalid("not a file".into()));
        };
        if offset > size {
            return Err(Error::Invalid("chunk offset".into()));
        }
        let mut file = self.share.open_read(&self.sources[index])?;
        if file.metadata()?.len() != size {
            return Err(Error::Invalid("source size changed".into()));
        }
        file.seek(SeekFrom::Start(offset))?;
        let n = (size - offset).min(length as u64) as usize;
        let mut data = vec![0; n];
        file.read_exact(&mut data)?;
        let raw_len = data.len();
        Ok(Chunk {
            transfer: self.manifest.id,
            index,
            offset,
            hash: *blake3::hash(&data).as_bytes(),
            data,
            raw_len,
            compressed: false,
        })
    }
    /// Compress only when useful. Already compressed formats bypass compression.
    pub fn read_chunk_compressed(
        &self,
        index: usize,
        offset: u64,
        length: usize,
        accepted: &Accepted,
    ) -> Result<Chunk> {
        let mut chunk = self.read_chunk(index, offset, length, accepted)?;
        let ext = self.manifest.items[index]
            .path
            .as_str()
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if chunk.data.len() < 1024
            || matches!(
                ext.as_str(),
                "zip"
                    | "gz"
                    | "xz"
                    | "7z"
                    | "jpg"
                    | "jpeg"
                    | "png"
                    | "mp4"
                    | "mkv"
                    | "webp"
                    | "pdf"
                    | "zst"
            )
        {
            return Ok(chunk);
        }
        let sample = &chunk.data[..chunk.data.len().min(4096)];
        let mut counts = [0u16; 256];
        for &byte in sample {
            counts[byte as usize] += 1;
        }
        if counts.iter().filter(|&&n| n != 0).count() > 240
            && usize::from(*counts.iter().max().unwrap()) < sample.len() / 60
        {
            return Ok(chunk);
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&chunk.data)?;
        let compressed = encoder.finish()?;
        if compressed.len() + 32 < chunk.data.len() {
            chunk.data = compressed;
            chunk.compressed = true;
        }
        Ok(chunk)
    }
}
/// An explicit local acceptance. Never create it solely from an untrusted message.
#[derive(Clone, Copy, Debug)]
pub struct Accepted {
    id: Uuid,
}
impl Accepted {
    pub fn confirm(id: Uuid) -> Self {
        Self { id }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Chunk {
    pub transfer: Uuid,
    pub index: usize,
    pub offset: u64,
    pub hash: [u8; 32],
    pub data: Vec<u8>,
    pub raw_len: usize,
    pub compressed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionPolicy {
    Ask,
    Skip,
    Rename,
    Overwrite,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverwriteConfirmation {
    Denied,
    Confirmed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub transfer: Uuid,
    pub index: usize,
    pub stage: Uuid,
    pub offset: u64,
    pub prefix_hash: [u8; 32],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finalized {
    Written(RelPath),
    Skipped,
}

pub struct Receiver {
    share: AuthorizedShare,
    manifest: Manifest,
    destination: RelPath,
    policy: CollisionPolicy,
    overwrite: OverwriteConfirmation,
    completed: Arc<Mutex<HashSet<usize>>>,
}
impl Receiver {
    pub fn new(
        share: AuthorizedShare,
        manifest: Manifest,
        destination: RelPath,
        policy: CollisionPolicy,
        overwrite: OverwriteConfirmation,
    ) -> Result<Self> {
        Self::with_limits(
            share,
            manifest,
            destination,
            policy,
            overwrite,
            TransferLimits::default(),
        )
    }
    pub fn with_limits(
        share: AuthorizedShare,
        manifest: Manifest,
        destination: RelPath,
        policy: CollisionPolicy,
        overwrite: OverwriteConfirmation,
        limits: TransferLimits,
    ) -> Result<Self> {
        share.check(Operation::Write)?;
        let size = manifest.validate()?;
        if size > limits.max_bytes || manifest.items.len() > limits.max_entries {
            return Err(Error::Limit("configured transfer size"));
        }
        share.directory(&destination)?;
        if policy == CollisionPolicy::Overwrite {
            share.check(Operation::Delete)?;
            if overwrite != OverwriteConfirmation::Confirmed {
                return Err(Error::Denied);
            }
        }
        if size > share.available_space()? {
            return Err(Error::DiskFull);
        }
        Ok(Self {
            share,
            manifest,
            destination,
            policy,
            overwrite,
            completed: Arc::default(),
        })
    }
    /// Create directories in depth order. Existing directories are accepted only after no-follow opening.
    pub fn create_directories(&mut self) -> Result<()> {
        self.share.check(Operation::Write)?;
        let mut dirs: Vec<_> = self
            .manifest
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(i.kind, Kind::Directory))
            .collect();
        dirs.sort_by_key(|(_, i)| i.path.as_str().matches('/').count());
        for (index, item) in dirs {
            let path = self.destination_join(&item.path)?;
            match self.share.create_dir(&path) {
                Ok(()) => (),
                Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    self.share.directory(&path)?;
                }
                Err(e) => return Err(e),
            }
            self.completed.lock().unwrap().insert(index);
        }
        Ok(())
    }
    fn destination_join(&self, path: &RelPath) -> Result<RelPath> {
        RelPath::new(if self.destination.is_root() {
            path.as_str().to_owned()
        } else {
            format!("{}/{}", self.destination.as_str(), path.as_str())
        })
    }
    pub fn start_file(&self, index: usize, resume: Option<&Checkpoint>) -> Result<IncomingFile> {
        self.share.check(Operation::Write)?;
        if self.completed.lock().unwrap().contains(&index) {
            return Err(Error::Invalid("file already completed".into()));
        }
        let item = self
            .manifest
            .items
            .get(index)
            .ok_or_else(|| Error::Invalid("file index".into()))?;
        let Kind::File { size, hash } = item.kind else {
            return Err(Error::Invalid("not a file".into()));
        };
        let dest = self.destination_join(&item.path)?;
        let (dir, name) = self.share.parent(&dest)?;
        let stage_id = Uuid::new_v4();
        let stage = format!(".relay-part-{}-{index}-{stage_id}", self.manifest.id);
        let mut opts = OpenOptions::new();
        opts.read(true)
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        #[cfg(windows)]
        {
            use cap_std::fs::OpenOptionsExt;
            opts.share_mode(0);
        }
        let mut file = dir.open_with(&stage, &opts)?;
        if !file.metadata()?.is_file() {
            return Err(Error::Denied);
        }
        let mut hasher = blake3::Hasher::new();
        let mut offset = 0;
        let resume_result = (|| -> Result<()> {
            if let Some(cp) = resume {
                if cp.transfer != self.manifest.id
                    || cp.index != index
                    || cp.offset > size
                    || cp.stage.is_nil()
                {
                    return Err(Error::Invalid("invalid resume checkpoint".into()));
                }
                // Never reopen an existing partial file for writing. A local hard link
                // must not turn a resume request into a write to another file.
                let old_stage = format!(".relay-part-{}-{index}-{}", self.manifest.id, cp.stage);
                let mut read = OpenOptions::new();
                read.read(true).follow(FollowSymlinks::No);
                let mut previous = dir.open_with(&old_stage, &read)?;
                if !previous.metadata()?.is_file() || previous.metadata()?.len() < cp.offset {
                    return Err(Error::Invalid("invalid partial file".into()));
                }
                let mut buf = vec![0; 256 * 1024];
                let mut remaining = cp.offset;
                while remaining > 0 {
                    self.share.check(Operation::Write)?;
                    let limit = remaining.min(buf.len() as u64) as usize;
                    let n = previous.read(&mut buf[..limit])?;
                    if n == 0 {
                        return Err(Error::Integrity);
                    }
                    hasher.update(&buf[..n]);
                    file.write_all(&buf[..n])?;
                    remaining -= n as u64;
                }
                if hasher.finalize().as_bytes() != &cp.prefix_hash {
                    return Err(Error::Integrity);
                }
                file.sync_data()?;
                offset = cp.offset;
                drop(previous);
                let _ = dir.remove_file(old_stage);
            }
            Ok(())
        })();
        if let Err(error) = resume_result {
            drop(file);
            let _ = dir.remove_file(&stage);
            return Err(error);
        }
        Ok(IncomingFile {
            share: self.share.clone(),
            transfer: self.manifest.id,
            index,
            stage_id,
            size,
            hash,
            offset,
            hasher,
            file: Some(file),
            cleanup_on_drop: true,
            dir,
            stage,
            name,
            dest,
            policy: self.policy,
            overwrite: self.overwrite,
            completed: self.completed.clone(),
        })
    }
    pub fn is_complete(&self) -> bool {
        self.completed.lock().unwrap().len() == self.manifest.items.len()
    }
    /// Recover a previously finalized item after a restart by verifying its contents.
    pub fn verify_existing(&self, index: usize) -> Result<()> {
        let item = self
            .manifest
            .items
            .get(index)
            .ok_or_else(|| Error::Invalid("file index".into()))?;
        let path = self.destination_join(&item.path)?;
        match item.kind {
            Kind::Directory => {
                self.share.check(Operation::Read)?;
                self.share.directory(&path)?;
            }
            Kind::File { size, hash } => {
                let mut file = self.share.open_read(&path)?;
                if file.metadata()?.len() != size {
                    return Err(Error::Integrity);
                }
                let mut hasher = blake3::Hasher::new();
                let mut buf = vec![0; 256 * 1024];
                let mut left = size;
                while left > 0 {
                    self.share.check(Operation::Read)?;
                    let limit = left.min(buf.len() as u64) as usize;
                    let n = file.read(&mut buf[..limit])?;
                    if n == 0 {
                        return Err(Error::Integrity);
                    }
                    hasher.update(&buf[..n]);
                    left -= n as u64;
                }
                if hasher.finalize().as_bytes() != &hash {
                    return Err(Error::Integrity);
                }
            }
        }
        self.completed.lock().unwrap().insert(index);
        Ok(())
    }
}

pub struct IncomingFile {
    share: AuthorizedShare,
    transfer: Uuid,
    index: usize,
    stage_id: Uuid,
    size: u64,
    hash: [u8; 32],
    offset: u64,
    hasher: blake3::Hasher,
    file: Option<File>,
    cleanup_on_drop: bool,
    dir: cap_std::fs::Dir,
    stage: String,
    name: String,
    dest: RelPath,
    policy: CollisionPolicy,
    overwrite: OverwriteConfirmation,
    completed: Arc<Mutex<HashSet<usize>>>,
}
impl IncomingFile {
    pub fn write_chunk(&mut self, chunk: &Chunk) -> Result<()> {
        self.share.check(Operation::Write)?;
        if chunk.transfer != self.transfer
            || chunk.index != self.index
            || chunk.offset != self.offset
            || chunk.data.is_empty()
            || chunk.data.len() > MAX_CHUNK
            || chunk.raw_len == 0
            || chunk.raw_len > MAX_CHUNK
            || (chunk.raw_len as u64) > self.size - self.offset
        {
            return Err(Error::Invalid("invalid chunk coordinates or size".into()));
        }
        let decoded;
        let data = if chunk.compressed {
            let mut out = Vec::new();
            ZlibDecoder::new(chunk.data.as_slice())
                .take(chunk.raw_len as u64 + 1)
                .read_to_end(&mut out)?;
            decoded = out;
            decoded.as_slice()
        } else {
            chunk.data.as_slice()
        };
        if data.len() != chunk.raw_len || blake3::hash(data).as_bytes() != &chunk.hash {
            return Err(Error::Integrity);
        }
        let written = self.file.as_mut().ok_or(Error::Cancelled)?.write_all(data);
        if let Err(error) = written {
            // A partial OS write makes this handle unsuitable for retry.
            self.file.take();
            return Err(error.into());
        }
        self.hasher.update(data);
        self.offset += data.len() as u64;
        Ok(())
    }
    pub fn checkpoint(&mut self) -> Result<Checkpoint> {
        self.share.check(Operation::Write)?;
        self.file.as_mut().ok_or(Error::Cancelled)?.sync_data()?;
        Ok(Checkpoint {
            transfer: self.transfer,
            index: self.index,
            stage: self.stage_id,
            offset: self.offset,
            prefix_hash: *self.hasher.finalize().as_bytes(),
        })
    }
    /// Retain the staged file after its checkpoint has been saved durably.
    /// Call this only after persisting a checkpoint returned by `checkpoint`.
    pub fn retain_for_resume(&mut self) {
        self.cleanup_on_drop = false;
    }
    /// Leave the partial file for a later explicit resume.
    pub fn pause(mut self) -> Result<Checkpoint> {
        let checkpoint = self.checkpoint()?;
        self.retain_for_resume();
        Ok(checkpoint)
    }
    pub fn cancel(mut self) -> Result<()> {
        self.cleanup_on_drop = true;
        self.file.take();
        self.dir.remove_file(&self.stage)?;
        self.cleanup_on_drop = false;
        Ok(())
    }
    pub fn finish(mut self) -> Result<Finalized> {
        self.share.check(Operation::Write)?;
        if self.offset != self.size || self.hasher.finalize().as_bytes() != &self.hash {
            return Err(Error::Integrity);
        }
        let file = self.file.as_mut().ok_or(Error::Cancelled)?;
        if file.metadata()?.len() != self.size {
            return Err(Error::Integrity);
        }
        file.sync_all()?;
        self.file.take();
        if self.policy == CollisionPolicy::Overwrite
            && self.overwrite == OverwriteConfirmation::Confirmed
        {
            self.share.check(Operation::Delete)?;
            self.dir.rename(&self.stage, &self.dir, &self.name)?;
            self.cleanup_on_drop = false;
            self.completed.lock().unwrap().insert(self.index);
            return Ok(Finalized::Written(self.dest.clone()));
        }
        for n in 0..10_000 {
            let name = if n == 0 {
                self.name.clone()
            } else {
                format!("{} ({n})", self.name)
            };
            match crate::scope::rename_exclusive(&self.dir, &self.stage, &self.dir, &name, true) {
                Ok(()) => {
                    self.cleanup_on_drop = false;
                    self.completed.lock().unwrap().insert(self.index);
                    let dest = if n == 0 {
                        self.dest.clone()
                    } else {
                        self.dest.parent().join(&name)?
                    };
                    return Ok(Finalized::Written(dest));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match self.policy {
                    CollisionPolicy::Skip => {
                        self.dir.remove_file(&self.stage)?;
                        self.cleanup_on_drop = false;
                        self.completed.lock().unwrap().insert(self.index);
                        return Ok(Finalized::Skipped);
                    }
                    CollisionPolicy::Rename => continue,
                    _ => return Err(Error::Collision),
                },
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::Limit("collision attempts"))
    }
}

impl Drop for IncomingFile {
    fn drop(&mut self) {
        if self.cleanup_on_drop {
            // Windows denies removal while the exclusive staging handle is open.
            self.file.take();
            if let Err(error) = self.dir.remove_file(&self.stage) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("Could not remove incomplete Relay transfer: {error}");
                }
            }
        }
    }
}

/// Local copy using the same verified streaming path used by a remote transfer.
/// The destination is a new path within the same authorized share.
pub fn copy_within(
    share: &AuthorizedShare,
    from: &RelPath,
    to: &RelPath,
    mut progress: impl FnMut(u64, u64),
) -> Result<()> {
    if from.is_root()
        || to.is_root()
        || from == to
        || to
            .as_str()
            .to_lowercase()
            .starts_with(&format!("{}/", from.as_str().to_lowercase()))
    {
        return Err(Error::Invalid("invalid copy destination".into()));
    }
    let prepared =
        PreparedTransfer::prepare(share.clone(), "local".into(), std::slice::from_ref(from))?;
    let mut manifest = prepared.manifest.clone();
    let old_name = from.as_str().rsplit('/').next().unwrap();
    let new_name = to.as_str().rsplit('/').next().unwrap();
    for item in &mut manifest.items {
        let suffix = item
            .path
            .as_str()
            .strip_prefix(old_name)
            .ok_or(Error::Integrity)?;
        item.path = RelPath::new(format!("{new_name}{suffix}"))?;
    }
    let total = manifest.validate()?;
    let mut receiver = Receiver::new(
        share.clone(),
        manifest.clone(),
        to.parent(),
        CollisionPolicy::Ask,
        OverwriteConfirmation::Denied,
    )?;
    receiver.create_directories()?;
    let accept = Accepted::confirm(manifest.id);
    let mut transferred = 0;
    for (index, item) in manifest.items.iter().enumerate() {
        let Kind::File { size, .. } = item.kind else {
            continue;
        };
        let mut file = receiver.start_file(index, None)?;
        let mut offset = 0;
        while offset < size {
            let chunk = prepared.read_chunk(index, offset, 256 * 1024, &accept)?;
            file.write_chunk(&chunk)?;
            offset += chunk.data.len() as u64;
            transferred += chunk.data.len() as u64;
            progress(transferred, total);
        }
        file.finish()?;
    }
    Ok(())
}
/// Move using the platform's no-replace rename primitive. Cross-filesystem moves fail safely.
pub fn move_within(
    share: &AuthorizedShare,
    from: &RelPath,
    to: &RelPath,
    confirmation: crate::scope::DeleteConfirmation,
) -> Result<()> {
    if confirmation != crate::scope::DeleteConfirmation::Confirmed {
        return Err(Error::Denied);
    }
    share.rename(from, to)
}
