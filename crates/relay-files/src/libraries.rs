//! Locally configured, read-only shared folders. Paths never leave the host.
use crate::{
    Error, Result,
    scope::{AuthorizedShare, Permissions, Shares},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MAX_LIBRARIES: usize = 32;
const MAX_STORE: u64 = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Library {
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
}

pub struct LibraryStore {
    directory: PathBuf,
}

impl LibraryStore {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn read(&self) -> Result<Vec<Library>> {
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
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(".libraries.lock"))?;
        lock.lock_exclusive()?;
        let mut libraries = self.read()?;
        let result = update(&mut libraries)?;
        let data =
            serde_json::to_vec_pretty(&libraries).map_err(|e| Error::Invalid(e.to_string()))?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        temp.persist(self.directory.join("libraries.json"))
            .map_err(|e| e.error)?;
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
        let share = shares.add(library.name, &library.path, true)?;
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
    fn persisted_roots_are_scoped_and_revoked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("shared");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("file.txt"), b"hello").unwrap();
        let store = LibraryStore::new(temp.path().join("config"));
        let library = store.add("Documents".into(), &root).unwrap();
        assert!(store.add("Duplicate".into(), &root).is_err());
        let share = store.open(library.id, "paired").unwrap();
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
        assert!(store.list().unwrap().is_empty());
    }
}
