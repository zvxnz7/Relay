//! Transport-neutral request and event types. Authenticate before dispatching requests.
use crate::{
    Error, RelPath, Result,
    scope::{AuthorizedShare, DeleteConfirmation, ListOptions, Page},
    transfer::{self, Chunk, Manifest},
};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FsRequest {
    List {
        path: RelPath,
        offset: usize,
        limit: usize,
        filter: String,
        hidden: bool,
        sort: u8,
        descending: bool,
    },
    Metadata {
        path: RelPath,
    },
    CreateDirectory {
        path: RelPath,
    },
    Rename {
        from: RelPath,
        to: RelPath,
    },
    Copy {
        from: RelPath,
        to: RelPath,
    },
    Delete {
        path: RelPath,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum FsResponse {
    Page(Page),
    Metadata(crate::scope::Entry),
    Done,
}
/// Confirmation comes from the receiving endpoint's local policy or user interface.
pub struct LocalApproval {
    pub delete: bool,
}
/// A frontend can use this for local/remote panels and cross-device drops.
/// A drop is a request for user approval, and never starts a transfer by itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DropTarget {
    pub device: String,
    pub share: Uuid,
    pub directory: RelPath,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DropOffer {
    pub manifest: Manifest,
    pub target: DropTarget,
}
impl DropOffer {
    pub fn validate(&self) -> Result<()> {
        self.manifest.validate()?;
        if self.target.device.is_empty()
            || self.target.device.len() > 256
            || self.target.share.is_nil()
        {
            return Err(Error::Invalid("drop target".into()));
        }
        Ok(())
    }
}
pub fn execute(
    share: &AuthorizedShare,
    request: FsRequest,
    approval: LocalApproval,
) -> Result<FsResponse> {
    match request {
        FsRequest::List {
            path,
            offset,
            limit,
            filter,
            hidden,
            sort,
            descending,
        } => {
            if filter.len() > 1024 {
                return Err(Error::Limit("filter"));
            }
            let sort = match sort {
                0 => crate::scope::Sort::Name,
                1 => crate::scope::Sort::Size,
                2 => crate::scope::Sort::Modified,
                _ => return Err(Error::Invalid("sort".into())),
            };
            Ok(FsResponse::Page(share.list(
                &path,
                ListOptions {
                    offset,
                    limit,
                    filter,
                    hidden,
                    sort,
                    descending,
                },
            )?))
        }
        FsRequest::Metadata { path } => Ok(FsResponse::Metadata(share.metadata(&path)?)),
        FsRequest::CreateDirectory { path } => {
            share.create_dir(&path)?;
            Ok(FsResponse::Done)
        }
        FsRequest::Rename { from, to } => {
            share.rename(&from, &to)?;
            Ok(FsResponse::Done)
        }
        FsRequest::Copy { from, to } => {
            transfer::copy_within(share, &from, &to, |_, _| {})?;
            Ok(FsResponse::Done)
        }
        FsRequest::Delete { path } => {
            if !approval.delete {
                return Err(Error::Denied);
            }
            share.delete(&path, DeleteConfirmation::Confirmed)?;
            Ok(FsResponse::Done)
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Message {
    Offer(Manifest),
    Accept {
        id: Uuid,
    },
    Reject {
        id: Uuid,
    },
    Chunk(Chunk),
    Progress {
        id: Uuid,
        bytes: u64,
    },
    Pause {
        id: Uuid,
    },
    Cancel {
        id: Uuid,
    },
    Resume {
        id: Uuid,
        index: usize,
        offset: u64,
        prefix_hash: [u8; 32],
    },
    Complete {
        id: Uuid,
    },
    Failed {
        id: Uuid,
        code: FailureCode,
    },
    /// A panel transfer request. Receipt never implies local approval.
    DropOffer(Box<DropOffer>),
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum FailureCode {
    Denied,
    Invalid,
    Collision,
    Integrity,
    DiskFull,
    Cancelled,
    Io,
}
impl From<&Error> for FailureCode {
    fn from(error: &Error) -> Self {
        match error {
            Error::Denied => Self::Denied,
            Error::Collision => Self::Collision,
            Error::Integrity => Self::Integrity,
            Error::DiskFull => Self::DiskFull,
            Error::Cancelled => Self::Cancelled,
            Error::Invalid(_) | Error::Limit(_) => Self::Invalid,
            Error::Io(_) => Self::Io,
        }
    }
}
impl Message {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Offer(m) => {
                m.validate()?;
            }
            Self::DropOffer(offer) => offer.validate()?,
            Self::Chunk(c)
                if c.data.is_empty()
                    || c.data.len() > transfer::MAX_CHUNK
                    || c.raw_len == 0
                    || c.raw_len > transfer::MAX_CHUNK =>
            {
                return Err(Error::Limit("chunk"));
            }
            _ => (),
        }
        Ok(())
    }
}
/// Bounded mock adapter. A full channel returns the message to the caller for backpressure.
pub struct LocalSender(SyncSender<Message>);
pub fn local_channel(capacity: usize) -> Result<(LocalSender, Receiver<Message>)> {
    if !(1..=64).contains(&capacity) {
        return Err(Error::Limit("channel capacity"));
    }
    let (tx, rx) = mpsc::sync_channel(capacity);
    Ok((LocalSender(tx), rx))
}
impl LocalSender {
    pub fn try_send(&self, message: Message) -> std::result::Result<(), TrySendError<Message>> {
        self.0.try_send(message)
    }
}
