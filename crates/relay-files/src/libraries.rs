//! Locally configured, read-only shared folders. Paths never leave the host.
use crate::{
    Error, Result,
    scope::{AuthorizedShare, Authorizer, Operation, Permissions, Shares},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

const MAX_LIBRARIES: usize = 32;
const MAX_STORE: u64 = 1024 * 1024;

fn persist_config(mut file: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    let mut retries = if cfg!(windows) { 5 } else { 0 };
    loop {
        match file.persist(path) {
            Ok(_) => return Ok(()),
            Err(error)
                if retries > 0 && error.error.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                // Windows can briefly deny replacement while a scanner opens
                // the destination. Keep the lock and retry the same file.
                file = error.file;
                std::thread::sleep(std::time::Duration::from_millis(5 << (5 - retries)));
                retries -= 1;
            }
            Err(error) => return Err(error.error.into()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Library {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
}

pub struct LibraryStore {
    directory: PathBuf,
}

/// A library can be removed by another process while a transfer is active.
/// Recheck the persisted identity and root before each operation.
struct LibraryAuthorizer {
    directory: PathBuf,
    id: Uuid,
    path: PathBuf,
    peer: String,
}
impl Authorizer for LibraryAuthorizer {
    fn allows(&self, device: &str, share: Uuid, operation: Operation) -> bool {
        device == self.peer
            && share == self.id
            && operation == Operation::Read
            && LibraryStore::new(self.directory.clone())
                .read()
                .is_ok_and(|libraries| {
                    libraries
                        .iter()
                        .any(|library| library.id == self.id && library.path == self.path)
                })
    }
}

impl LibraryStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn lock_file(&self) -> Result<fs::File> {
        Ok(fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(".libraries.lock"))?)
    }

    fn read(&self) -> Result<Vec<Library>> {
        match fs::metadata(&self.directory) {
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        }
        // Windows cannot reliably replace a file while another process has
        // it open. Keep readers and atomic replacements mutually consistent.
        let lock = self.lock_file()?;
        FileExt::lock_shared(&lock)?;
        self.read_unlocked()
    }

    fn read_unlocked(&self) -> Result<Vec<Library>> {
        let file = match fs::File::open(self.directory.join("libraries.json")) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_STORE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_STORE {
            return Err(Error::Limit("library configuration"));
        }
        let libraries: Vec<Library> = serde_json::from_slice(&bytes)
            .map_err(|e| Error::Invalid(format!("invalid library configuration: {e}")))?;
        if libraries.len() > MAX_LIBRARIES
            || libraries
                .iter()
                .any(|l| l.id.is_nil() || !valid_name(&l.name) || !l.path.is_absolute())
        {
            return Err(Error::Invalid("invalid library configuration".into()));
        }
        Ok(libraries)
    }

    pub fn list(&self) -> Result<Vec<Library>> {
        self.read()
    }

    fn change<T>(&self, update: impl FnOnce(&mut Vec<Library>) -> Result<T>) -> Result<T> {
        fs::create_dir_all(&self.directory)?;
        let lock = self.lock_file()?;
        FileExt::lock_exclusive(&lock)?;
        let mut libraries = self.read_unlocked()?;
        let result = update(&mut libraries)?;
        let data =
            serde_json::to_vec_pretty(&libraries).map_err(|e| Error::Invalid(e.to_string()))?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        persist_config(temp, &self.directory.join("libraries.json"))?;
        Ok(result)
    }

    /// Only call after a local user chooses the folder.
    pub fn add(&self, name: String, path: &Path) -> Result<Library> {
        let name = name.trim().to_owned();
        if !valid_name(&name) || !path.is_absolute() {
            return Err(Error::Invalid(
                "a name and absolute folder path are required".into(),
            ));
        }
        let path = path.canonicalize()?;
        if !path.is_dir() {
            return Err(Error::Invalid("library root must be a directory".into()));
        }
        self.change(|libraries| {
            if libraries.len() >= MAX_LIBRARIES || libraries.iter().any(|l| l.path == path) {
                return Err(Error::Invalid(
                    "library already shared or limit reached".into(),
                ));
            }
            let library = Library {
                id: Uuid::new_v4(),
                name,
                path,
            };
            libraries.push(library.clone());
            Ok(library)
        })
    }

    pub fn remove(&self, id: Uuid) -> Result<()> {
        self.change(|libraries| {
            let index = libraries
                .iter()
                .position(|l| l.id == id)
                .ok_or(Error::Denied)?;
            libraries.remove(index);
            Ok(())
        })
    }

    /// Open a locally configured root with read-only capability access for a peer.
    pub fn open(&self, id: Uuid, peer: &str) -> Result<AuthorizedShare> {
        let library = self
            .read()?
            .into_iter()
            .find(|l| l.id == id)
            .ok_or(Error::Denied)?;
        let shares = Shares::default();
        let authorizer = Arc::new(LibraryAuthorizer {
            directory: self.directory.clone(),
            id,
            path: library.path.clone(),
            peer: peer.to_owned(),
        });
        let share = shares.add_authorized(id, library.name, &library.path, true, authorizer)?;
        shares.grant(
            share,
            peer.to_owned(),
            Permissions {
                read: true,
                ..Default::default()
            },
        )?;
        shares.open(share, peer)
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RelPath, scope::ListOptions};

    #[test]
    fn readers_can_recheck_grants_during_atomic_updates() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("shared");
        fs::create_dir(&root).unwrap();
        let directory = temp.path().join("config");
        let store = LibraryStore::new(&directory);
        let initial = store.add("Shared".into(), &root).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let reader_barrier = Arc::clone(&barrier);
        let reader = std::thread::spawn(move || {
            let store = LibraryStore::new(directory);
            reader_barrier.wait();
            for _ in 0..100 {
                assert!(store.list().unwrap().len() <= 1);
            }
        });
        barrier.wait();
        store.remove(initial.id).unwrap();
        for _ in 0..20 {
            let library = store.add("Shared".into(), &root).unwrap();
            store.remove(library.id).unwrap();
        }
        reader.join().unwrap();
    }

    #[test]
    fn persisted_roots_are_scoped_and_revoked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("shared");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("file.txt"), b"hello").unwrap();
        let store = LibraryStore::new(temp.path().join("config"));
        let library = store.add("Documents".into(), &root).unwrap();
        assert!(store.add("Duplicate".into(), &root).is_err());
        let share = store.open(library.id, "paired").unwrap();
        assert_eq!(share.id(), library.id);
        assert_eq!(
            share
                .list(&RelPath::root(), ListOptions::default())
                .unwrap()
                .total,
            1
        );
        assert!(share.create_dir(&RelPath::new("other").unwrap()).is_err());
        store.remove(library.id).unwrap();
        assert!(store.open(library.id, "paired").is_err());
        assert!(matches!(share.check(Operation::Read), Err(Error::Denied)));
        assert!(
            share
                .list(&RelPath::root(), ListOptions::default())
                .is_err()
        );
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn existing_transfer_cannot_read_after_library_revocation() {
        use crate::transfer::{Accepted, PreparedTransfer};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("shared");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("file.txt"), b"synthetic data").unwrap();
        let directory = temp.path().join("config");
        let store = LibraryStore::new(directory.clone());
        let library = store.add("Documents".into(), &root).unwrap();
        let share = store.open(library.id, "paired").unwrap();
        let transfer = PreparedTransfer::prepare(
            share,
            "source".into(),
            &[crate::RelPath::new("file.txt").unwrap()],
        )
        .unwrap();
        let accepted = Accepted::confirm(transfer.manifest.id);
        assert!(transfer.read_chunk(0, 0, 4, &accepted).is_ok());
        // A separate store represents another process changing local settings.
        LibraryStore::new(directory).remove(library.id).unwrap();
        assert!(matches!(
            transfer.read_chunk(0, 4, 4, &accepted),
            Err(Error::Denied)
        ));
    }

    #[test]
    fn existing_handle_denies_changed_or_invalid_library_configuration() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("shared");
        let other = temp.path().join("other");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&other).unwrap();
        let directory = temp.path().join("config");
        let store = LibraryStore::new(directory.clone());
        let library = store.add("Documents".into(), &root).unwrap();
        let share = store.open(library.id, "paired").unwrap();
        let config = directory.join("libraries.json");
        let original = fs::read(&config).unwrap();
        let mut libraries = store.list().unwrap();
        libraries[0].path = other;
        fs::write(&config, serde_json::to_vec(&libraries).unwrap()).unwrap();
        assert!(matches!(share.check(Operation::Read), Err(Error::Denied)));
        fs::write(&config, b"invalid configuration").unwrap();
        assert!(matches!(share.check(Operation::Read), Err(Error::Denied)));
        fs::write(&config, original).unwrap();
        assert!(share.check(Operation::Read).is_ok());
    }
}
