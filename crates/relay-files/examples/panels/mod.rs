use relay_files::{
    Error, RelPath, Result,
    drops::{AcceptedDrop, DropApproval, DropOptions},
    scope::{Permissions, Shares},
    transfer::PreparedTransfer,
    transport::{DropOffer, DropTarget},
};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod ole;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
pub use linux::run;
#[cfg(windows)]
pub use windows::run;
#[cfg(not(any(windows, target_os = "linux")))]
pub fn run(_: std::rc::Rc<Model>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    Err("native panels require Windows or Linux".into())
}

pub struct Panel {
    pub device: &'static str,
    pub sample: PathBuf,
    input_root: PathBuf,
    root: PathBuf,
    share: Uuid,
}
pub struct Model {
    pub panels: Vec<Panel>,
    shares: Shares,
}
pub struct Selection {
    pub source: usize,
    pub target: usize,
    paths: Vec<RelPath>,
}
impl Model {
    pub fn new(temp: &Path) -> Result<Self> {
        let shares = Shares::default();
        let mut panels = Vec::new();
        for device in ["Local", "Remote A", "Remote B"] {
            let root = temp.join(device);
            fs::create_dir(&root)?;
            let sample = root.join(format!("{device} sample.txt"));
            fs::write(&sample, format!("Synthetic Relay file from {device}\n"))?;
            let input_root = root.clone();
            let root = root.canonicalize()?;
            let share = shares.add(device.into(), &root, false)?;
            shares.grant(
                share,
                "local-demo".into(),
                Permissions {
                    read: true,
                    ..Default::default()
                },
            )?;
            for source in ["Local", "Remote A", "Remote B"] {
                shares.grant(
                    share,
                    source.into(),
                    Permissions {
                        read: true,
                        write: true,
                        delete: false,
                    },
                )?;
            }
            panels.push(Panel {
                device,
                sample: sample.canonicalize()?,
                input_root,
                root,
                share,
            });
        }
        Ok(Self { panels, shares })
    }
    /// Resolve only files inside the demo's temporary roots. Never accept an
    /// arbitrary path supplied by a native drag source.
    pub fn resolve(&self, files: &[PathBuf], target: usize) -> Result<Selection> {
        if target >= self.panels.len() || files.is_empty() || files.len() > 32 {
            return Err(Error::Denied);
        }
        let mut source = None;
        let mut paths = Vec::new();
        for file in files {
            // Reject unrelated paths before canonicalizing. In particular, do
            // not resolve a network path supplied by an arbitrary drag source.
            let local = self.panels.iter().any(|panel| {
                [&panel.input_root, &panel.root].iter().any(|root| {
                    file.strip_prefix(root).is_ok_and(|relative| {
                        !relative.as_os_str().is_empty()
                            && relative
                                .components()
                                .all(|c| matches!(c, Component::Normal(_)))
                    })
                })
            });
            if !local {
                return Err(Error::Denied);
            }
            let file = file.canonicalize()?;
            let (index, relative) = self
                .panels
                .iter()
                .enumerate()
                .find_map(|(i, panel)| file.strip_prefix(&panel.root).ok().map(|p| (i, p)))
                .ok_or(Error::Denied)?;
            if index == target || source.is_some_and(|s| s != index) {
                return Err(Error::Denied);
            }
            source = Some(index);
            let parts = relative
                .components()
                .map(|component| match component {
                    Component::Normal(name) => name.to_str().ok_or(Error::Denied),
                    _ => Err(Error::Denied),
                })
                .collect::<Result<Vec<_>>>()?;
            if parts.is_empty() {
                return Err(Error::Denied);
            }
            paths.push(RelPath::new(parts.join("/"))?);
        }
        Ok(Selection {
            source: source.ok_or(Error::Denied)?,
            target,
            paths,
        })
    }
    /// Call only after the user confirms the displayed source and destination.
    pub fn copy(&self, selection: Selection) -> Result<()> {
        let source = &self.panels[selection.source];
        let target = &self.panels[selection.target];
        let prepared = PreparedTransfer::prepare(
            self.shares.open(source.share, "local-demo")?,
            source.device.into(),
            &selection.paths,
        )?;
        let offer = DropOffer {
            manifest: prepared.manifest.clone(),
            target: DropTarget {
                device: target.device.into(),
                share: target.share,
                directory: RelPath::root(),
            },
        };
        AcceptedDrop::accept(
            offer,
            source.device,
            target.device,
            self.shares.open(target.share, source.device)?,
            DropApproval::Confirmed,
            DropOptions::default(),
        )?
        .bridge(&prepared, 256 * 1024, || false, |_| {})
    }
    pub fn prompt(&self, selection: &Selection) -> String {
        format!(
            "Copy {} item(s) from {} to {}?",
            selection.paths.len(),
            self.panels[selection.source].device,
            self.panels[selection.target].device
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_demo_paths_without_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let model = Model::new(temp.path()).unwrap();
        assert!(
            model
                .resolve(std::slice::from_ref(&model.panels[0].sample), 1)
                .is_ok()
        );
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, b"outside").unwrap();
        assert!(matches!(model.resolve(&[outside], 1), Err(Error::Denied)));
        let traversal = model.panels[0].root.join("..").join("outside.txt");
        assert!(matches!(model.resolve(&[traversal], 1), Err(Error::Denied)));
    }
}

/// Map the exact client position of a native drop into one of three panels.
#[cfg(windows)]
fn panel_at(x: i32, width: i32) -> Option<usize> {
    if width <= 0 || x < 0 || x >= width {
        return None;
    }
    Some((i64::from(x) * 3 / i64::from(width)) as usize)
}
