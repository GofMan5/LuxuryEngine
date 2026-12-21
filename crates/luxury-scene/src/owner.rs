//! Cooperative authoring ownership on tested local Windows filesystems.
//! The root directory capability is also the only handle used to read project
//! documents or create the sentinel. This is not a process sandbox or protection
//! from hostile same-account writers. Inspection APIs remain separate and do not
//! take locks.
use crate::{CommandGateway, SceneSnapshot, Uuid, capability::ProjectDirectory};
use std::{fmt, fs::File, io, path::Path};

#[derive(Debug)]
pub enum OwnerError {
    Busy,
    Unsupported,
    Io(io::Error),
}
impl fmt::Display for OwnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("PROJECT_BUSY: another owner holds the project lock"),
            Self::Unsupported => {
                f.write_str("PROJECT_OWNER_UNSUPPORTED: local Windows owner locking only")
            }
            Self::Io(error) => write!(f, "PROJECT_OWNER_IO: {error}"),
        }
    }
}
impl std::error::Error for OwnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}
impl From<io::Error> for OwnerError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Retain this guard for the WHOLE authoring host lifetime. Drop closes OS
/// handles and releases ownership; never remove the persistent sentinel file.
/// An owned SceneSnapshot does NOT retain this guard or confer authorization.
#[must_use = "Dropping ProjectOwner releases the project lock"]
pub struct ProjectOwner {
    // Drop the lock before the root capability, never clone/expose handles.
    _lock: File,
    directory: ProjectDirectory,
}
impl ProjectOwner {
    /// Nonblocking exclusive lock BEFORE loading any project documents.
    /// Opens one root directory capability and creates an empty
    /// .luxury-owner.lock through it if absent; existing contents are untouched.
    /// Observed reparse points and UNC roots are rejected; document reads and
    /// the sentinel stay relative to that one handle. Caller must select a
    /// tested local filesystem: a mapped network drive is NOT detected here.
    /// Network FS and hostile concurrent path replacement are unsupported.
    /// Other platforms fail closed.
    pub fn try_acquire(root: &Path) -> Result<Self, OwnerError> {
        #[cfg(windows)]
        {
            acquire_windows(root)
        }
        #[cfg(not(windows))]
        {
            let _ = root;
            Err(OwnerError::Unsupported)
        }
    }

    /// Metadata only, while self holds the lock. No PNG decode/scripts/GPU.
    /// Reads through the retained root capability, not the original path.
    /// The returned snapshot may outlive self but is not an ownership lease.
    pub fn load_snapshot(&self) -> io::Result<SceneSnapshot> {
        SceneSnapshot::new(self.directory.load()?)
    }

    /// Loads one authoring gateway and transfers the exclusive lock to it.
    /// Dropping the gateway or failing to load releases the lock.
    /// The saver is bound to the startup document and its loaded bytes, never
    /// to a path supplied by a tool request.
    pub fn into_gateway(self, session_id: Uuid) -> io::Result<CommandGateway> {
        let (loaded, saver) = self.directory.load_with_saver()?;
        Ok(CommandGateway::from_owner(loaded, session_id, saver, self))
    }

    /// Explicit recovery after an interrupted save left the startup scene
    /// missing or unreadable. The manifest must still load; the backup must
    /// parse as a complete scene for it, otherwise nothing is installed.
    /// Callers decide to do this only after `into_gateway` failed with a
    /// document error — recovery is never automatic and never silent.
    pub fn recover_backup(self) -> io::Result<Self> {
        self.directory.recover_startup_backup()?;
        Ok(self)
    }
}

#[cfg(windows)]
fn acquire_windows(root: &Path) -> Result<ProjectOwner, OwnerError> {
    use std::{
        fs::{OpenOptions, TryLockError},
        os::windows::fs::OpenOptionsExt,
        path::{Component, Prefix},
    };
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2; // No FILE_SHARE_DELETE.
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000; // Open a directory handle.

    crate::reject_links(root)?;
    let root = root.canonicalize()?;
    if !matches!(root.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return Err(OwnerError::Unsupported);
    }
    // Read access is required to open descendants relative to this directory
    // handle. No inheritance is requested by Rust's standard File open.
    let directory = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .security_qos_flags(0)
        .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
        .open(&root)?;
    let metadata = directory.metadata()?;
    if !metadata.is_dir() || crate::is_link(&metadata) {
        return Err(crate::invalid("Owner root must be a nonlinked directory").into());
    }
    let directory = ProjectDirectory::from_directory_handle(directory);
    let lock = directory.open_owner_lock()?;
    match lock.try_lock() {
        Ok(()) => Ok(ProjectOwner {
            _lock: lock,
            directory,
        }),
        Err(TryLockError::WouldBlock) => Err(OwnerError::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}
