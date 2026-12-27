//! Handle-relative filesystem access. Shares start private and grants are checked on every operation.
use crate::{Error, RelPath, Result};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, Metadata, OpenOptions},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, mpsc},
    time::Duration,
    time::UNIX_EPOCH,
};
use uuid::Uuid;

pub type DeviceId = String;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permissions {
    pub read: bool,
    pub write: bool,
    pub delete: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Read,
    Write,
    Delete,
}
pub trait Authorizer: Send + Sync {
    fn allows(&self, device: &str, share: Uuid, operation: Operation) -> bool;
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShareInfo {
    pub id: Uuid,
    pub name: String,
    pub read_only: bool,
}
struct Share {
    info: ShareInfo,
    dir: Dir,
    root: PathBuf,
    grants: RwLock<HashMap<DeviceId, Permissions>>,
    authorizer: Option<Arc<dyn Authorizer>>,
}
impl Share {
    fn allows(&self, device: &str, operation: Operation) -> bool {
        let Some(p) = self.grants.read().unwrap().get(device).copied() else {
            return false;
        };
        let allowed = match operation {
            Operation::Read => p.read,
            Operation::Write => p.write && !self.info.read_only,
            Operation::Delete => p.delete && !self.info.read_only,
        };
        allowed
            && self
                .authorizer
                .as_ref()
                .is_none_or(|a| a.allows(device, self.info.id, operation))
    }
}
#[derive(Default)]
pub struct Shares {
    shares: RwLock<HashMap<Uuid, Arc<Share>>>,
}
impl Shares {
    /// Only call from trusted local configuration. The root is never supplied by a remote request.
    pub fn add(&self, name: String, root: &Path, read_only: bool) -> Result<Uuid> {
        self.add_share(Uuid::new_v4(), name, root, read_only, None)
    }
    /// Bind a persisted share to its current local authorization policy.
    pub(crate) fn add_authorized(
        &self,
        id: Uuid,
        name: String,
        root: &Path,
        read_only: bool,
        authorizer: Arc<dyn Authorizer>,
    ) -> Result<Uuid> {
        self.add_share(id, name, root, read_only, Some(authorizer))
    }
    fn add_share(
        &self,
        id: Uuid,
        name: String,
        root: &Path,
        read_only: bool,
        authorizer: Option<Arc<dyn Authorizer>>,
    ) -> Result<Uuid> {
        if id.is_nil() {
            return Err(Error::Invalid("share identity".into()));
        }
        let dir = Dir::open_ambient_dir(root, ambient_authority())?;
        let share = Share {
            info: ShareInfo {
                id,
                name,
                read_only,
            },
            dir,
            root: root.to_owned(),
            grants: RwLock::new(HashMap::new()),
            authorizer,
        };
        let mut shares = self.shares.write().unwrap();
        if shares.contains_key(&id) {
            return Err(Error::Invalid("duplicate share identity".into()));
        }
        shares.insert(id, Arc::new(share));
        Ok(id)
    }
    pub fn grant(&self, id: Uuid, device: DeviceId, permissions: Permissions) -> Result<()> {
        if device.is_empty() || device.len() > 256 {
            return Err(Error::Invalid("device identity".into()));
        }
        let shares = self.shares.read().unwrap();
        let share = shares.get(&id).ok_or(Error::Denied)?;
        share.grants.write().unwrap().insert(device, permissions);
        Ok(())
    }
    pub fn revoke(&self, id: Uuid, device: &str) -> Result<()> {
        let shares = self.shares.read().unwrap();
        shares
            .get(&id)
            .ok_or(Error::Denied)?
            .grants
            .write()
            .unwrap()
            .remove(device);
        Ok(())
    }
    pub fn list(&self, device: &str) -> Vec<ShareInfo> {
        self.shares
            .read()
            .unwrap()
            .values()
            .filter(|s| s.allows(device, Operation::Read))
            .map(|s| s.info.clone())
            .collect()
    }
    pub fn open(&self, id: Uuid, device: &str) -> Result<AuthorizedShare> {
        let share = self
            .shares
            .read()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or(Error::Denied)?;
        let access = AuthorizedShare {
            share,
            device: device.to_owned(),
        };
        access.check(Operation::Read)?;
        Ok(access)
    }
}
impl Authorizer for Shares {
    fn allows(&self, device: &str, id: Uuid, operation: Operation) -> bool {
        let shares = self.shares.read().unwrap();
        let Some(share) = shares.get(&id) else {
            return false;
        };
        share.allows(device, operation)
    }
}
/// Local setup UI only. Remote callers should receive the explicitly granted shares.
pub struct LocalRoot {
    pub path: PathBuf,
    pub total: u64,
    pub available: u64,
}
pub fn local_roots() -> Vec<LocalRoot> {
    sysinfo::Disks::new_with_refreshed_list()
        .iter()
        .map(|d| LocalRoot {
            path: d.mount_point().to_owned(),
            total: d.total_space(),
            available: d.available_space(),
        })
        .collect()
}
#[derive(Clone)]
pub struct AuthorizedShare {
    share: Arc<Share>,
    device: DeviceId,
}
impl AuthorizedShare {
    pub fn id(&self) -> Uuid {
        self.share.info.id
    }
    /// Identity whose current grants are checked for every operation.
    pub fn principal(&self) -> &str {
        &self.device
    }
    /// Watch the share root for invalidation. Events contain no filenames.
    pub fn watch(&self) -> Result<ShareWatch> {
        use notify::Watcher;
        self.check(Operation::Read)?;
        let (notifications, handler) = WatchNotifications::channel();
        let mut watcher = notify::recommended_watcher(handler)
            .map_err(|e| Error::Io(std::io::Error::other(e)))?;
        watcher
            .watch(&self.share.root, notify::RecursiveMode::NonRecursive)
            .map_err(|e| Error::Io(std::io::Error::other(e)))?;
        Ok(ShareWatch {
            _watcher: watcher,
            notifications,
            share: self.clone(),
        })
    }
    pub fn check(&self, op: Operation) -> Result<()> {
        if self.share.allows(&self.device, op) {
            Ok(())
        } else {
            Err(Error::Denied)
        }
    }
    /// Resolve each directory through an open handle without following links.
    pub(crate) fn directory(&self, path: &RelPath) -> Result<Dir> {
        let mut dir = self.share.dir.try_clone()?;
        if !path.is_root() {
            for component in path.as_str().split('/') {
                dir = dir.open_dir_nofollow(component)?;
                #[cfg(windows)]
                if windows_attributes(&dir)?
                    & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                    != 0
                {
                    return Err(Error::Denied);
                }
            }
        }
        Ok(dir)
    }
    pub(crate) fn parent(&self, path: &RelPath) -> Result<(Dir, String)> {
        if path.is_root() {
            return Err(Error::Invalid("operation on share root".into()));
        }
        let name = path.as_str().rsplit('/').next().unwrap().to_owned();
        Ok((self.directory(&path.parent())?, name))
    }
    pub(crate) fn open_read(&self, path: &RelPath) -> Result<File> {
        self.check(Operation::Read)?;
        let (dir, name) = self.parent(path)?;
        let mut opts = OpenOptions::new();
        opts.read(true).follow(FollowSymlinks::No);
        let f = dir.open_with(name, &opts)?;
        #[cfg(windows)]
        if windows_attributes(&f)?
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(Error::Denied);
        }
        if !f.metadata()?.is_file() {
            return Err(Error::Invalid("not a regular file".into()));
        }
        Ok(f)
    }
    pub fn metadata(&self, path: &RelPath) -> Result<Entry> {
        self.check(Operation::Read)?;
        if path.is_root() {
            return Err(Error::Invalid("use directory listing for root".into()));
        }
        let (dir, name) = self.parent(path)?;
        #[cfg(windows)]
        if windows_entry_attributes(&dir, &name)?
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(Error::Denied);
        }
        let meta = dir.symlink_metadata(&name)?;
        entry(path.clone(), &meta)
    }
    pub fn list(&self, path: &RelPath, options: ListOptions) -> Result<Page> {
        self.check(Operation::Read)?;
        if options.limit == 0 || options.limit > 256 {
            return Err(Error::Invalid("page size must be 1..=256".into()));
        }
        let dir = self.directory(path)?;
        let mut entries = Vec::new();
        let filter = options.filter.to_lowercase();
        for (scanned, item) in dir.entries()?.enumerate() {
            let item = item?;
            if scanned >= 100_000 {
                return Err(Error::Limit("directory entries"));
            }
            if scanned % 256 == 0 {
                self.check(Operation::Read)?;
            }
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if !options.hidden && name.starts_with('.') {
                continue;
            }
            if !name.to_lowercase().contains(&filter) {
                continue;
            }
            #[cfg(windows)]
            {
                use windows_sys::Win32::Storage::FileSystem::{
                    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
                };
                let Ok(attributes) = windows_entry_attributes(&dir, &name) else {
                    continue;
                };
                if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
                    || (!options.hidden && attributes & FILE_ATTRIBUTE_HIDDEN != 0)
                {
                    continue;
                }
            }
            let Ok(child) = path.join(&name) else {
                continue;
            };
            let meta = dir.symlink_metadata(&name)?;
            if let Ok(e) = entry(child, &meta) {
                entries.push(e);
            }
        }
        entries.sort_by(|a, b| {
            let order = match options.sort {
                Sort::Name => a
                    .path
                    .as_str()
                    .to_lowercase()
                    .cmp(&b.path.as_str().to_lowercase()),
                Sort::Size => a.size.cmp(&b.size),
                Sort::Modified => a.modified_ms.cmp(&b.modified_ms),
            }
            .then_with(|| a.path.cmp(&b.path));
            if options.descending {
                order.reverse()
            } else {
                order
            }
        });
        let total = entries.len();
        Ok(Page {
            entries: entries
                .into_iter()
                .skip(options.offset)
                .take(options.limit)
                .collect(),
            total,
        })
    }
    pub fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.check(Operation::Write)?;
        let (dir, name) = self.parent(path)?;
        dir.create_dir(name)?;
        Ok(())
    }
    /// Atomically rename a file or directory without replacing an existing entry.
    pub fn rename(&self, from: &RelPath, to: &RelPath) -> Result<()> {
        self.check(Operation::Write)?;
        self.check(Operation::Delete)?;
        let (src, sn) = self.parent(from)?;
        let (dst, dn) = self.parent(to)?;
        let meta = src.symlink_metadata(&sn)?;
        if !(meta.is_file() || meta.is_dir()) || meta.file_type().is_symlink() {
            return Err(Error::Denied);
        }
        rename_exclusive(&src, &sn, &dst, &dn, from.parent() == to.parent()).map_err(collision)
    }
    pub fn delete(&self, path: &RelPath, confirmation: DeleteConfirmation) -> Result<()> {
        self.check(Operation::Delete)?;
        if confirmation != DeleteConfirmation::Confirmed {
            return Err(Error::Denied);
        }
        let (dir, name) = self.parent(path)?;
        let meta = dir.symlink_metadata(&name)?;
        if meta.file_type().is_symlink() {
            return Err(Error::Denied);
        }
        if meta.is_dir() {
            dir.remove_dir(name)?;
        } else if meta.is_file() {
            dir.remove_file(name)?;
        } else {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub(crate) fn available_space(&self) -> Result<u64> {
        Ok(fs2::available_space(&self.share.root)?)
    }
}
pub struct ShareWatch {
    _watcher: notify::RecommendedWatcher,
    notifications: WatchNotifications,
    share: AuthorizedShare,
}
impl ShareWatch {
    /// Wait for a root invalidation. An error means the host should recreate the watch.
    pub fn next(&self, timeout: Duration) -> Result<bool> {
        self.share.check(Operation::Read)?;
        let result = self.notifications.next(timeout);
        // A grant can be revoked while the caller is waiting.
        self.share.check(Operation::Read)?;
        result
    }
}

/// Coalesce ordinary invalidations while retaining errors even when the channel is full.
struct WatchNotifications {
    events: mpsc::Receiver<()>,
    error: Arc<Mutex<Option<notify::Error>>>,
}
impl WatchNotifications {
    fn channel() -> (
        Self,
        impl FnMut(notify::Result<notify::Event>) + Send + 'static,
    ) {
        let (send, events) = mpsc::sync_channel(1);
        let error = Arc::new(Mutex::new(None));
        let pending_error = error.clone();
        let handler = move |event: notify::Result<notify::Event>| {
            if let Err(error) = event {
                pending_error.lock().unwrap().get_or_insert(error);
            }
            // A full channel already wakes the consumer, which also checks for errors.
            let _ = send.try_send(());
        };
        (Self { events, error }, handler)
    }

    fn next(&self, timeout: Duration) -> Result<bool> {
        let take_error = || {
            self.error
                .lock()
                .unwrap()
                .take()
                .map(|error| Error::Io(std::io::Error::other(error)))
        };
        if let Some(error) = take_error() {
            return Err(error);
        }
        let event = self.events.recv_timeout(timeout);
        if let Some(error) = take_error() {
            return Err(error);
        }
        match event {
            Ok(()) => Ok(true),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::Io(std::io::Error::new(
                ErrorKind::BrokenPipe,
                "share watcher stopped",
            ))),
        }
    }
}
#[cfg(windows)]
fn windows_attributes(handle: &impl std::os::windows::io::AsRawHandle) -> std::io::Result<u32> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_BASIC_INFO::default();
    // The buffer has the size and alignment required for FileBasicInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileBasicInfo,
            (&mut info as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(info.FileAttributes)
    }
}
#[cfg(windows)]
fn windows_entry_attributes(dir: &Dir, name: &str) -> std::io::Result<u32> {
    use cap_std::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
    };
    let mut opts = OpenOptions::new();
    opts.read(true)
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .follow(FollowSymlinks::No);
    windows_attributes(&dir.open_with(name, &opts)?)
}
#[cfg(any(target_os = "linux", target_os = "android", target_os = "ios"))]
pub(crate) fn rename_exclusive(
    src: &Dir,
    name: &str,
    dst: &Dir,
    target: &str,
    _same_directory: bool,
) -> std::io::Result<()> {
    use rustix::fs::{RenameFlags, renameat_with};
    renameat_with(src, name, dst, target, RenameFlags::NOREPLACE).map_err(Into::into)
}
#[cfg(windows)]
pub(crate) fn rename_exclusive(
    src: &Dir,
    name: &str,
    dst: &Dir,
    target: &str,
    same_directory: bool,
) -> std::io::Result<()> {
    use cap_fs_ext::OpenOptionsMaybeDirExt;
    use cap_std::fs::OpenOptionsExt;
    use std::{
        mem::{offset_of, size_of},
        os::windows::io::AsRawHandle,
        ptr,
    };
    use windows_sys::{
        Wdk::Storage::FileSystem::{
            FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
        },
        Win32::{
            Foundation::RtlNtStatusToDosError,
            Storage::FileSystem::{
                DELETE, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
                FILE_READ_ATTRIBUTES, FILE_TRAVERSE, SYNCHRONIZE,
            },
            System::IO::IO_STATUS_BLOCK,
        },
    };
    let mut opts = OpenOptions::new();
    opts.read(true)
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .follow(FollowSymlinks::No);
    let file = src
        .open_with(name, &opts)
        .map_err(|e| std::io::Error::new(e.kind(), format!("open rename source: {e}")))?;
    let target_handle =
        if same_directory {
            None
        } else {
            if windows_attributes(&file)?
                & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                != 0
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "reparse point",
                ));
            }
            let mut target_opts = OpenOptions::new();
            target_opts
                .read(true)
                .access_mode(
                    FILE_ADD_FILE
                        | FILE_ADD_SUBDIRECTORY
                        | FILE_TRAVERSE
                        | FILE_READ_ATTRIBUTES
                        | SYNCHRONIZE,
                )
                .maybe_dir(true)
                .follow(FollowSymlinks::No);
            Some(dst.open_with(".", &target_opts).map_err(|e| {
                std::io::Error::new(e.kind(), format!("open rename directory: {e}"))
            })?)
        };
    let wide: Vec<u16> = target.encode_utf16().collect();
    let start = offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = size_of::<FILE_RENAME_INFORMATION>() + wide.len() * size_of::<u16>();
    let mut storage = vec![
        0usize;
        bytes.div_ceil(size_of::<usize>()).max(
            size_of::<FILE_RENAME_INFORMATION>().div_ceil(size_of::<usize>())
        )
    ];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    // The aligned allocation includes the variable-length UTF-16 filename.
    let status = unsafe {
        ptr::write(
            info,
            FILE_RENAME_INFORMATION {
                Anonymous: Default::default(),
                RootDirectory: target_handle
                    .as_ref()
                    .map_or(ptr::null_mut(), AsRawHandle::as_raw_handle),
                FileNameLength: (wide.len() * 2) as u32,
                FileName: [0],
            },
        );
        ptr::copy_nonoverlapping(
            wide.as_ptr(),
            storage.as_mut_ptr().cast::<u8>().add(start).cast::<u16>(),
            wide.len(),
        );
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut IO_STATUS_BLOCK::default(),
            info.cast(),
            bytes as u32,
            FileRenameInformation,
        )
    };
    if status < 0 {
        let error =
            std::io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32);
        Err(error)
    } else {
        Ok(())
    }
}
fn collision(e: std::io::Error) -> Error {
    if e.kind() == ErrorKind::AlreadyExists {
        Error::Collision
    } else {
        e.into()
    }
}
fn entry(path: RelPath, meta: &Metadata) -> Result<Entry> {
    if meta.file_type().is_symlink() || !(meta.is_file() || meta.is_dir()) {
        return Err(Error::Denied);
    }
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.into_std().duration_since(UNIX_EPOCH).ok())
        .and_then(|d| u64::try_from(d.as_millis()).ok());
    Ok(Entry {
        path,
        directory: meta.is_dir(),
        size: if meta.is_file() { meta.len() } else { 0 },
        modified_ms,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteConfirmation {
    Confirmed,
    Declined,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: RelPath,
    pub directory: bool,
    pub size: u64,
    pub modified_ms: Option<u64>,
}
#[derive(Clone, Copy, Debug)]
pub enum Sort {
    Name,
    Size,
    Modified,
}
#[derive(Clone, Debug)]
pub struct ListOptions {
    pub offset: usize,
    pub limit: usize,
    pub sort: Sort,
    pub descending: bool,
    pub hidden: bool,
    pub filter: String,
}
impl Default for ListOptions {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 128,
            sort: Sort::Name,
            descending: false,
            hidden: false,
            filter: String::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub total: usize,
}

#[cfg(test)]
mod watch_tests {
    use super::*;

    #[test]
    fn watcher_errors_survive_a_full_notification_queue() {
        let (notifications, mut handler) = WatchNotifications::channel();
        handler(Ok(notify::Event::new(notify::EventKind::Any)));
        handler(Err(notify::Error::generic("watch failed")));
        let error = notifications.next(Duration::ZERO).unwrap_err();
        assert!(matches!(error, Error::Io(_)));
        assert!(error.to_string().contains("watch failed"));
        assert!(notifications.next(Duration::ZERO).unwrap());
        assert!(!notifications.next(Duration::ZERO).unwrap());
        drop(handler);
        assert!(matches!(
            notifications.next(Duration::ZERO),
            Err(Error::Io(_))
        ));
    }

    #[test]
    fn share_watch_reports_changes_and_denies_revoked_access() {
        let temp = tempfile::tempdir().unwrap();
        let shares = Shares::default();
        let id = shares.add("Test".into(), temp.path(), true).unwrap();
        shares
            .grant(
                id,
                "peer".into(),
                Permissions {
                    read: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let watch = shares.open(id, "peer").unwrap().watch().unwrap();
        std::fs::write(temp.path().join("file.txt"), b"test").unwrap();
        assert!(watch.next(Duration::from_secs(5)).unwrap());
        shares.revoke(id, "peer").unwrap();
        assert!(matches!(watch.next(Duration::ZERO), Err(Error::Denied)));
    }
}
