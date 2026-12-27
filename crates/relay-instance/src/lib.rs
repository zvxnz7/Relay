//! Per-user Linux desktop instance coordination through a private Unix socket.
#![cfg(target_os = "linux")]

use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use fs2::FileExt;

/// Result of attempting to acquire the desktop instance.
pub enum Acquired {
    /// This process owns the lock and can start the desktop.
    Primary(Instance),
    /// The existing desktop has been asked to show its window.
    Activated,
}

/// Owns the exclusive lock and activation socket.
pub struct Instance {
    _lock: File,
    socket: PathBuf,
    listener: Option<UnixListener>,
}

impl Instance {
    /// Acquire a private per-user instance directory or activate the owner.
    pub fn acquire(directory: &Path) -> io::Result<Acquired> {
        if let Some(parent) = directory.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(directory)?;
        // The socket can activate the window, so its directory must be private.
        let uid = unsafe { libc::geteuid() };
        if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Relay instance directory must be owned by the current user with mode 0700",
            ));
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(directory.join("instance.lock"))?;
        let socket = directory.join("activate.sock");
        match lock.try_lock_exclusive() {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                for _ in 0..40 {
                    if UnixStream::connect(&socket).is_ok() {
                        return Ok(Acquired::Activated);
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                return Err(io::Error::new(
                    ErrorKind::TimedOut,
                    "The existing Relay instance did not respond",
                ));
            }
            Err(error) => return Err(error),
        }
        match fs::symlink_metadata(&socket) {
            Ok(metadata) if metadata.file_type().is_socket() && metadata.uid() == uid => {
                fs::remove_file(&socket)?;
            }
            Ok(_) => {
                return Err(io::Error::new(
                    ErrorKind::PermissionDenied,
                    "Unexpected Relay activation socket path",
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(&socket)?;
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Acquired::Primary(Self {
            _lock: lock,
            socket,
            listener: Some(listener),
        }))
    }

    /// Listen for activation until the returned guard is dropped.
    pub fn listen(mut self, activate: impl Fn() + Send + 'static) -> io::Result<Listener> {
        let listener = self
            .listener
            .take()
            .ok_or_else(|| io::Error::other("Missing activation socket"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("relay-instance".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok(_) => activate(),
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(50))
                        }
                        Err(error) => {
                            tracing::warn!(%error, "Relay activation socket failed");
                            break;
                        }
                    }
                }
            })?;
        Ok(Listener {
            _instance: self,
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.socket)
            && error.kind() != ErrorKind::NotFound
        {
            tracing::warn!(%error, "Could not remove Relay activation socket");
        }
    }
}

/// Keeps the activation worker and instance lock alive with the application.
pub struct Listener {
    _instance: Instance,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::warn!("Relay activation worker stopped unexpectedly");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_instance_activates_primary_and_cleanup_releases_lock() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("instance");
        let Acquired::Primary(instance) = Instance::acquire(&directory).unwrap() else {
            panic!("primary")
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        let listener = instance
            .listen(move || {
                let _ = sender.send(());
            })
            .unwrap();
        assert!(matches!(
            Instance::acquire(&directory).unwrap(),
            Acquired::Activated
        ));
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(listener);
        assert!(!directory.join("activate.sock").exists());
        assert!(matches!(
            Instance::acquire(&directory).unwrap(),
            Acquired::Primary(_)
        ));
    }

    #[test]
    fn refuses_public_or_symlinked_directories() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("public");
        fs::create_dir(&directory).unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Instance::acquire(&directory).is_err());
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&directory, &link).unwrap();
        assert!(Instance::acquire(&link).is_err());
    }
}
