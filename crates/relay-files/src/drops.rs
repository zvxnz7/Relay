//! Local approval and routing for drops between device panels.
//!
//! The host authenticates the source and resolves the destination share. No
//! network connection or UI is created here. A drop never starts a transfer
//! until the receiving host grants local approval.
use crate::{
    Error, Result,
    scope::{AuthorizedShare, Operation},
    transfer::{
        Accepted, CollisionPolicy, Finalized, Kind, MAX_CHUNK, Manifest, OverwriteConfirmation,
        PreparedTransfer, Receiver, TransferLimits,
    },
    transport::DropOffer,
};

/// A local user decision. Never construct this from a remote message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropApproval {
    Confirmed,
    Declined,
}

/// Local policy for a paired controller that forwards another device's files.
/// This decision must never be taken from a remote message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelayPermission {
    Allowed,
    Denied,
}

/// The authenticated connection identity and the destination's local relay policy.
pub struct RelayContext<'a> {
    pub authenticated_controller: &'a str,
    pub permission: RelayPermission,
}

#[derive(Clone, Copy)]
pub struct DropOptions {
    pub collision: CollisionPolicy,
    pub overwrite: OverwriteConfirmation,
    pub limits: TransferLimits,
}

impl Default for DropOptions {
    fn default() -> Self {
        Self {
            collision: CollisionPolicy::Ask,
            overwrite: OverwriteConfirmation::Denied,
            limits: TransferLimits::default(),
        }
    }
}

/// An accepted destination, usable with the ordinary chunk receiver over any
/// authenticated transport. The host can send an acceptance for `manifest.id`
/// only after this object has been constructed successfully.
pub struct AcceptedDrop {
    manifest: Manifest,
    receiver: Receiver,
}

impl AcceptedDrop {
    pub fn accept(
        offer: DropOffer,
        authenticated_source: &str,
        destination_device: &str,
        share: AuthorizedShare,
        approval: DropApproval,
        options: DropOptions,
    ) -> Result<Self> {
        if offer.manifest.source_device != authenticated_source {
            return Err(Error::Denied);
        }
        Self::accept_for_principal(
            offer,
            authenticated_source,
            destination_device,
            share,
            approval,
            options,
        )
    }

    /// Accept a transfer forwarded by a locally authorized, authenticated controller.
    /// The controller must authenticate the source and verify the source manifest
    /// before forwarding it. At the destination, the manifest's source is an
    /// assertion by that controller and must be displayed as such for approval.
    pub fn accept_relayed(
        offer: DropOffer,
        relay: RelayContext<'_>,
        destination_device: &str,
        share: AuthorizedShare,
        approval: DropApproval,
        options: DropOptions,
    ) -> Result<Self> {
        if relay.permission != RelayPermission::Allowed {
            return Err(Error::Denied);
        }
        Self::accept_for_principal(
            offer,
            relay.authenticated_controller,
            destination_device,
            share,
            approval,
            options,
        )
    }

    fn accept_for_principal(
        offer: DropOffer,
        principal: &str,
        destination_device: &str,
        share: AuthorizedShare,
        approval: DropApproval,
        options: DropOptions,
    ) -> Result<Self> {
        offer.validate()?;
        if approval != DropApproval::Confirmed
            || principal.is_empty()
            || offer.target.device != destination_device
            || destination_device.is_empty()
            || share.id() != offer.target.share
            || share.principal() != principal
        {
            return Err(Error::Denied);
        }
        share.check(Operation::Write)?;
        let receiver = Receiver::with_limits(
            share,
            offer.manifest.clone(),
            offer.target.directory,
            options.collision,
            options.overwrite,
            options.limits,
        )?;
        Ok(Self {
            manifest: offer.manifest,
            receiver,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Use the same receiver for ordered chunks, checkpoints and finalization.
    pub fn receiver(&self) -> &Receiver {
        &self.receiver
    }

    /// Create the approved directory structure before opening files.
    pub fn create_directories(&mut self) -> Result<()> {
        self.receiver.create_directories()
    }

    /// Bridge two independently authorized endpoints in one process. This is
    /// useful for local copies and simulated remote panels. A network host
    /// instead sends bounded chunks between its authenticated endpoints.
    pub fn bridge(
        mut self,
        source: &PreparedTransfer,
        chunk_size: usize,
        mut cancelled: impl FnMut() -> bool,
        mut event: impl FnMut(DropEvent),
    ) -> Result<()> {
        if source.manifest != self.manifest || !(1..=MAX_CHUNK).contains(&chunk_size) {
            return Err(Error::Invalid("drop source or chunk size".into()));
        }
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let total = self.manifest.validate()?;
        let accepted = Accepted::confirm(self.manifest.id);
        self.create_directories()?;
        let mut bytes = 0;
        for (index, item) in self.manifest.items.iter().enumerate() {
            let Kind::File { size, .. } = item.kind else {
                continue;
            };
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let mut file = self.receiver.start_file(index, None)?;
            let mut offset = 0;
            while offset < size {
                if cancelled() {
                    file.cancel()?;
                    return Err(Error::Cancelled);
                }
                let chunk = source.read_chunk(index, offset, chunk_size, &accepted)?;
                file.write_chunk(&chunk)?;
                offset += chunk.raw_len as u64;
                bytes += chunk.raw_len as u64;
                event(DropEvent::Progress { bytes, total });
            }
            event(DropEvent::FileFinished {
                index,
                result: file.finish()?,
            });
        }
        if !self.receiver.is_complete() {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum DropEvent {
    Progress { bytes: u64, total: u64 },
    FileFinished { index: usize, result: Finalized },
}
