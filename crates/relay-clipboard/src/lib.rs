//! Explicitly activated clipboard synchronization. Payloads are never logged or persisted here.
#[cfg(all(feature = "native", not(any(windows, target_os = "linux"))))]
compile_error!("relay-clipboard supports Windows and Linux");

#[cfg(feature = "native")]
pub mod native;
#[cfg(all(feature = "native", target_os = "linux"))]
mod wayland_monitor;
use bincode::Options;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use relay_files::transfer::Manifest;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Write},
};

pub const HARD_LIMIT: usize = 16 * 1024 * 1024;
/// Maximum combined payload returned by the collecting convenience API.
pub const MAX_PENDING_BYTES: usize = 64 * 1024 * 1024;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("clipboard synchronization is disabled or not authorized")]
    Disabled,
    #[error("invalid or oversized clipboard payload")]
    Invalid,
    #[error("native clipboard operation failed")]
    Native,
    #[error("file references require explicit local transfer preparation")]
    FilePreparation,
}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Format {
    Text,
    Html,
    Rtf,
    Image,
    Files,
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Representation {
    Text(String),
    Html(String),
    Rtf(String),
    /// Straight RGBA, row-major, with alpha preserved.
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Files(Manifest),
}
impl Representation {
    pub fn format(&self) -> Format {
        match self {
            Self::Text(_) => Format::Text,
            Self::Html(_) => Format::Html,
            Self::Rtf(_) => Format::Rtf,
            Self::Image { .. } => Format::Image,
            Self::Files(_) => Format::Files,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub representations: Vec<Representation>,
}
impl Snapshot {
    fn canonical(&self, limit: usize) -> Result<Vec<u8>> {
        if self.representations.is_empty() || self.representations.len() > 5 {
            return Err(Error::Invalid);
        }
        let mut reps: Vec<_> = self.representations.iter().collect();
        reps.sort_by_key(|r| r.format());
        if reps.windows(2).any(|p| p[0].format() == p[1].format()) {
            return Err(Error::Invalid);
        }
        let mut size = 0usize;
        for rep in &reps {
            let n = match rep {
                Representation::Text(s) | Representation::Html(s) | Representation::Rtf(s) => {
                    s.len()
                }
                Representation::Image {
                    width,
                    height,
                    rgba,
                } => {
                    let expected = u64::from(*width)
                        .checked_mul(u64::from(*height))
                        .and_then(|n| n.checked_mul(4))
                        .ok_or(Error::Invalid)?;
                    if *width == 0 || *height == 0 || expected != rgba.len() as u64 {
                        return Err(Error::Invalid);
                    }
                    rgba.len()
                }
                Representation::Files(m) => {
                    m.validate().map_err(|_| Error::Invalid)?;
                    codec(limit)
                        .serialized_size(m)
                        .map_err(|_| Error::Invalid)? as usize
                }
            };
            size = size.checked_add(n).ok_or(Error::Invalid)?;
            if size > limit.min(HARD_LIMIT) {
                return Err(Error::Invalid);
            }
        }
        #[derive(Serialize)]
        struct Canonical<'a> {
            representations: Vec<&'a Representation>,
        }
        codec(limit)
            .serialize(&Canonical {
                representations: reps,
            })
            .map_err(|_| Error::Invalid)
    }
    pub fn hash(&self, limit: usize) -> Result<[u8; 32]> {
        Ok(*blake3::hash(&self.canonical(limit)?).as_bytes())
    }
}
fn codec(limit: usize) -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(limit.min(HARD_LIMIT) as u64)
        .reject_trailing_bytes()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Disabled,
    Send,
    Receive,
    Both,
}
impl Direction {
    fn sends(self) -> bool {
        matches!(self, Self::Send | Self::Both)
    }
    fn receives(self) -> bool {
        matches!(self, Self::Receive | Self::Both)
    }
}
#[derive(Clone)]
pub struct Config {
    pub direction: Direction,
    pub formats: Vec<Format>,
    pub max_bytes: usize,
    pub compression: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            direction: Direction::Disabled,
            formats: vec![Format::Text],
            max_bytes: 8 * 1024 * 1024,
            compression: false,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Update {
    pub origin: String,
    pub revision: u64,
    pub hash: [u8; 32],
    pub compressed: bool,
    pub uncompressed_len: u32,
    pub payload: Vec<u8>,
}
impl Update {
    fn pack(origin: &str, revision: u64, snapshot: &Snapshot, config: &Config) -> Result<Self> {
        let bytes = snapshot.canonical(config.max_bytes)?;
        let hash = *blake3::hash(&bytes).as_bytes();
        let len = bytes.len() as u32;
        let mut compressed = false;
        let mut payload = bytes.clone();
        if config.compression {
            let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
            z.write_all(&bytes).map_err(|_| Error::Invalid)?;
            let candidate = z.finish().map_err(|_| Error::Invalid)?;
            if candidate.len() < bytes.len() {
                payload = candidate;
                compressed = true;
            }
        }
        Ok(Self {
            origin: origin.into(),
            revision,
            hash,
            compressed,
            uncompressed_len: len,
            payload,
        })
    }
    fn unpack(&self, limit: usize) -> Result<Snapshot> {
        let limit = limit.min(HARD_LIMIT);
        let len = self.uncompressed_len as usize;
        if len > limit || self.payload.len() > limit || len == 0 {
            return Err(Error::Invalid);
        }
        let bytes = if self.compressed {
            let mut out = Vec::new();
            ZlibDecoder::new(self.payload.as_slice())
                .take(len as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| Error::Invalid)?;
            out
        } else {
            self.payload.clone()
        };
        if bytes.len() != len || blake3::hash(&bytes).as_bytes() != &self.hash {
            return Err(Error::Invalid);
        }
        let snapshot: Snapshot = codec(limit)
            .deserialize(&bytes)
            .map_err(|_| Error::Invalid)?;
        if snapshot.hash(limit)? != self.hash {
            return Err(Error::Invalid);
        }
        Ok(snapshot)
    }
}
#[derive(Clone)]
pub struct Peer {
    pub direction: Direction,
    pub formats: Vec<Format>,
    pub max_bytes: usize,
    pub compression: bool,
}
/// Exchange only over the host application's authenticated control channel.
#[derive(Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub formats: Vec<Format>,
    pub max_bytes: u32,
    pub compression: bool,
}
impl Peer {
    /// Direction is expressed from this endpoint's perspective.
    pub fn from_capabilities(direction: Direction, capabilities: Capabilities) -> Self {
        Self {
            direction,
            formats: capabilities.formats,
            max_bytes: capabilities.max_bytes as usize,
            compression: capabilities.compression,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub enum Message {
    Capabilities(Capabilities),
    Update(Update),
    Disabled,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    RemoteSession,
    Manual,
}
/// Pass authenticated device identities from the host application.
#[derive(Clone)]
pub struct SyncEngine {
    device: String,
    config: Config,
    active: Option<Activation>,
    peers: BTreeMap<String, Peer>,
    clock: u64,
    winner: Option<(u64, String)>,
    last_applied: Option<[u8; 32]>,
    received: HashMap<String, u64>,
}
impl SyncEngine {
    pub fn new(device: String, config: Config) -> Result<Self> {
        if device.is_empty()
            || device.len() > 256
            || config.max_bytes == 0
            || config.max_bytes > HARD_LIMIT
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            device,
            config,
            active: None,
            peers: BTreeMap::new(),
            clock: 0,
            winner: None,
            last_applied: None,
            received: HashMap::new(),
        })
    }
    /// Call after explicit user consent. Manual activation permits one successful exchange.
    pub fn activate(&mut self, mode: Activation) -> Result<()> {
        if self.config.direction == Direction::Disabled {
            return Err(Error::Disabled);
        }
        if mode == Activation::Manual {
            // An explicit manual action may resend the current clipboard.
            self.last_applied = None;
        }
        self.active = Some(mode);
        Ok(())
    }
    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            formats: self.config.formats.clone(),
            max_bytes: self.config.max_bytes as u32,
            compression: self.config.compression,
        }
    }
    pub fn can_send(&self) -> bool {
        self.config.direction.sends()
    }
    pub fn disable(&mut self) {
        self.active = None;
        self.winner = None;
        self.last_applied = None;
        self.received.clear();
    }
    pub fn set_peer(&mut self, device: String, peer: Peer) -> Result<()> {
        if peer.max_bytes == 0
            || peer.max_bytes > HARD_LIMIT
            || peer.formats.len() > 5
            || device.is_empty()
            || device.len() > 256
            || device == self.device
            || self.peers.len() >= 128 && !self.peers.contains_key(&device)
        {
            return Err(Error::Invalid);
        }
        self.peers.insert(device, peer);
        Ok(())
    }
    pub fn remove_peer(&mut self, device: &str) {
        self.peers.remove(device);
        self.received.remove(device);
    }
    fn filter(&self, snapshot: &Snapshot, peer: &Peer) -> Snapshot {
        Snapshot {
            representations: snapshot
                .representations
                .iter()
                .filter(|r| {
                    self.config.formats.contains(&r.format()) && peer.formats.contains(&r.format())
                })
                .cloned()
                .collect(),
        }
    }
    /// Returns per-peer updates. A native change caused by applying a remote update is suppressed.
    pub fn local_change(&mut self, snapshot: &Snapshot) -> Result<Vec<(String, Update)>> {
        let mut out = Vec::new();
        let mut bytes = 0usize;
        self.local_change_with(snapshot, |id, update| {
            bytes = bytes
                .checked_add(update.payload.len())
                .ok_or(Error::Invalid)?;
            if bytes > MAX_PENDING_BYTES {
                return Err(Error::Invalid);
            }
            out.push((id.to_owned(), update));
            Ok(())
        })?;
        Ok(out)
    }
    /// Deliver one peer update at a time to a bounded host queue.
    pub fn local_change_with(
        &mut self,
        snapshot: &Snapshot,
        mut deliver: impl FnMut(&str, Update) -> Result<()>,
    ) -> Result<()> {
        if self.active.is_none() || !self.config.direction.sends() {
            return Err(Error::Disabled);
        }
        if snapshot
            .representations
            .iter()
            .any(|r| matches!(r, Representation::Files(m) if m.source_device != self.device))
        {
            return Err(Error::Invalid);
        }
        let hash = snapshot.hash(self.config.max_bytes)?;
        if self.last_applied == Some(hash) {
            return Ok(());
        }
        self.clock = self.clock.checked_add(1).ok_or(Error::Invalid)?;
        let revision = self.clock;
        for (id, peer) in &self.peers {
            if !peer.direction.sends() {
                continue;
            }
            let filtered = self.filter(snapshot, peer);
            if !filtered.representations.is_empty() {
                let mut negotiated = self.config.clone();
                negotiated.max_bytes = negotiated.max_bytes.min(peer.max_bytes);
                negotiated.compression &= peer.compression;
                // A smaller peer limit must not block other authorized peers.
                if let Ok(update) = Update::pack(&self.device, revision, &filtered, &negotiated) {
                    deliver(id, update)?;
                }
            }
        }
        self.last_applied = Some(hash);
        self.winner = Some((revision, self.device.clone()));
        if self.active == Some(Activation::Manual) {
            self.active = None;
        }
        Ok(())
    }
    /// Origin must equal the authenticated peer. A returned snapshot may be applied to the OS.
    pub fn receive(&mut self, peer_id: &str, update: &Update) -> Result<Option<Snapshot>> {
        if self.active.is_none() || !self.config.direction.receives() {
            return Err(Error::Disabled);
        }
        let peer = self.peers.get(peer_id).ok_or(Error::Disabled)?;
        if !peer.direction.receives() || update.origin != peer_id || update.revision == 0 {
            return Err(Error::Disabled);
        }
        if self
            .received
            .get(peer_id)
            .is_some_and(|r| *r >= update.revision)
        {
            return Ok(None);
        }
        if update.compressed && !(self.config.compression && peer.compression) {
            return Err(Error::Invalid);
        }
        let snapshot = update.unpack(self.config.max_bytes.min(peer.max_bytes))?;
        if snapshot
            .representations
            .iter()
            .any(|r| matches!(r, Representation::Files(m) if m.source_device != peer_id))
        {
            return Err(Error::Invalid);
        }
        if snapshot.representations.iter().any(|r| {
            !self.config.formats.contains(&r.format()) || !peer.formats.contains(&r.format())
        }) {
            return Err(Error::Invalid);
        }
        self.received.insert(peer_id.into(), update.revision);
        self.clock = self.clock.max(update.revision);
        let stamp = (update.revision, peer_id.to_owned());
        if self.winner.as_ref().is_some_and(|w| w >= &stamp) {
            return Ok(None);
        }
        if self.last_applied == Some(update.hash) {
            self.winner = Some(stamp);
            return Ok(None);
        }
        self.winner = Some(stamp);
        self.last_applied = Some(update.hash);
        if self.active == Some(Activation::Manual) {
            self.active = None;
        }
        Ok(Some(snapshot))
    }
    /// Record the actual OS projection after a remote write, including synthesized formats.
    pub fn acknowledge_native_projection(&mut self, snapshot: &Snapshot) -> Result<()> {
        if self.last_applied.is_none() {
            return Err(Error::Disabled);
        }
        self.last_applied = Some(snapshot.hash(self.config.max_bytes)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Config {
        Config {
            direction: Direction::Both,
            formats: vec![Format::Text, Format::Html, Format::Image],
            max_bytes: 4096,
            compression: true,
        }
    }
    fn text(s: &str) -> Snapshot {
        Snapshot {
            representations: vec![Representation::Text(s.into())],
        }
    }
    fn engine(id: &str, peers: &[&str]) -> SyncEngine {
        let mut e = SyncEngine::new(id.into(), config()).unwrap();
        for peer in peers {
            e.set_peer(
                (*peer).into(),
                Peer {
                    direction: Direction::Both,
                    formats: config().formats,
                    max_bytes: 4096,
                    compression: true,
                },
            )
            .unwrap();
        }
        e.activate(Activation::RemoteSession).unwrap();
        e
    }
    #[test]
    fn unicode_roundtrip_and_feedback_suppression() {
        let mut a = engine("a", &["b", "c"]);
        let mut b = engine("b", &["a"]);
        let updates = a
            .local_change(&text("Zażółć gęślą jaźń 日本語 🙂"))
            .unwrap();
        assert_eq!(updates.len(), 2);
        let update = &updates.iter().find(|(id, _)| id == "b").unwrap().1;
        let received = b.receive("a", update).unwrap().unwrap();
        assert!(b.receive("a", update).unwrap().is_none());
        assert!(b.local_change(&received).unwrap().is_empty());
        assert!(b.receive("forged", update).is_err());
    }
    #[test]
    fn concurrent_changes_have_deterministic_winner() {
        let mut a = engine("a", &["b"]);
        let mut b = engine("b", &["a"]);
        let au = a.local_change(&text("first")).unwrap().remove(0).1;
        let bu = b.local_change(&text("second")).unwrap().remove(0).1;
        assert!(a.receive("b", &bu).unwrap().is_some());
        assert!(b.receive("a", &au).unwrap().is_none());
    }
    #[test]
    fn bounds_compression_and_image_alpha() {
        let s = Snapshot {
            representations: vec![Representation::Image {
                width: 8,
                height: 8,
                rgba: vec![17; 256],
            }],
        };
        let mut u = Update::pack("a", 1, &s, &config()).unwrap();
        assert!(u.compressed);
        assert_eq!(
            u.unpack(4096).unwrap().hash(4096).unwrap(),
            s.hash(4096).unwrap()
        );
        u.uncompressed_len = u32::MAX;
        assert!(u.unpack(4096).is_err());
        let invalid = Snapshot {
            representations: vec![Representation::Image {
                width: u32::MAX,
                height: 2,
                rgba: vec![],
            }],
        };
        assert!(invalid.hash(4096).is_err());
        assert!(text(&"x".repeat(5000)).hash(4096).is_err());
    }
    #[test]
    fn default_disabled_and_manual_activation_ends() {
        let mut e = SyncEngine::new("a".into(), Config::default()).unwrap();
        assert!(e.activate(Activation::RemoteSession).is_err());
        assert!(e.local_change(&text("x")).is_err());
        let mut e = engine("a", &["b"]);
        e.activate(Activation::Manual).unwrap();
        assert_eq!(e.local_change(&text("x")).unwrap().len(), 1);
        assert!(e.local_change(&text("y")).is_err());
        e.disable();
        assert!(e.local_change(&text("z")).is_err());
    }
    #[test]
    fn tampered_payload_and_duplicate_formats_are_rejected() {
        let mut u = Update::pack("a", 1, &text("hello"), &config()).unwrap();
        u.hash[0] ^= 1;
        assert!(u.unpack(4096).is_err());
        let duplicate = Snapshot {
            representations: vec![
                Representation::Text("x".into()),
                Representation::Text("y".into()),
            ],
        };
        assert!(duplicate.hash(4096).is_err());
    }

    #[test]
    fn small_peer_limit_does_not_block_others_and_manual_can_resend() {
        let mut a = engine("a", &["b", "c"]);
        a.set_peer(
            "b".into(),
            Peer {
                direction: Direction::Both,
                formats: vec![Format::Text],
                max_bytes: 32,
                compression: true,
            },
        )
        .unwrap();
        let value = text(&"x".repeat(128));
        let updates = a.local_change(&value).unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].0, "c");
        a.activate(Activation::Manual).unwrap();
        assert_eq!(a.local_change(&value).unwrap().len(), 1);
    }

    #[test]
    fn streaming_delivery_failure_can_be_retried() {
        let mut a = engine("a", &["b", "c"]);
        let value = text("retry");
        assert!(
            a.local_change_with(&value, |_, _| Err(Error::Native))
                .is_err()
        );
        let mut delivered = Vec::new();
        a.local_change_with(&value, |peer, _| {
            delivered.push(peer.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(delivered, ["b", "c"]);
    }
}
