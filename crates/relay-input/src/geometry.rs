use crate::{Display, InputError, NormalizedPoint, Point, Rect, Result, Size};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Deserialize)]
#[serde(remote = "Size")]
struct SizeDef {
    width: u32,
    height: u32,
}

/// A remote display selected through the host's authenticated device registry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTarget {
    pub device_id: String,
    pub display_id: String,
    #[serde(with = "SizeDef")]
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub local_display_id: String,
    pub target: RemoteTarget,
}

fn last(origin: i32, length: u32) -> i64 {
    i64::from(origin) + i64::from(length) - 1
}

pub(crate) fn contains(rect: Rect, p: Point) -> bool {
    i64::from(p.x) >= i64::from(rect.x)
        && i64::from(p.x) <= last(rect.x, rect.width)
        && i64::from(p.y) >= i64::from(rect.y)
        && i64::from(p.y) <= last(rect.y, rect.height)
}

fn axis_normalize(p: i32, origin: i32, len: u32) -> u16 {
    if len <= 1 {
        return 0;
    }
    let offset = (i64::from(p) - i64::from(origin)).clamp(0, i64::from(len - 1));
    ((offset * 65535 + i64::from(len - 1) / 2) / i64::from(len - 1)) as u16
}

/// Map physical desktop pixels to inclusive normalized coordinates.
pub fn normalize(rect: Rect, point: Point) -> Result<NormalizedPoint> {
    valid_rect(rect)?;
    Ok(NormalizedPoint {
        x: axis_normalize(point.x, rect.x, rect.width),
        y: axis_normalize(point.y, rect.y, rect.height),
    })
}

fn axis_denormalize(p: u16, origin: i32, len: u32) -> i32 {
    (i64::from(origin) + (i64::from(p) * i64::from(len - 1) + 32767) / 65535) as i32
}

/// Convert normalized coordinates into physical pixels in the supplied rectangle.
pub fn denormalize(rect: Rect, point: NormalizedPoint) -> Result<Point> {
    valid_rect(rect)?;
    Ok(Point {
        x: axis_denormalize(point.x, rect.x, rect.width),
        y: axis_denormalize(point.y, rect.y, rect.height),
    })
}

fn valid_size(size: Size) -> Result<()> {
    size.bgra_len()
        .map(|_| ())
        .map_err(|e| InputError::Invalid(e.to_string()))
}

fn valid_rect(rect: Rect) -> Result<()> {
    valid_size(Size {
        width: rect.width,
        height: rect.height,
    })?;
    if last(rect.x, rect.width) > i64::from(i32::MAX)
        || last(rect.y, rect.height) > i64::from(i32::MAX)
    {
        return Err(InputError::Invalid("monitor rectangle overflows".into()));
    }
    Ok(())
}

fn overlaps(a: Rect, b: Rect) -> bool {
    i64::from(a.x) <= last(b.x, b.width)
        && i64::from(b.x) <= last(a.x, a.width)
        && i64::from(a.y) <= last(b.y, b.height)
        && i64::from(b.y) <= last(a.y, a.height)
}

/// All geometry is in physical pixels. DPI scaling belongs at the UI boundary.
#[derive(Clone, Debug)]
pub struct MonitorLayout {
    displays: Vec<Display>,
    assignments: HashMap<String, RemoteTarget>,
}

impl MonitorLayout {
    pub fn new(displays: Vec<Display>, assignments: Vec<Assignment>) -> Result<Self> {
        let mut ids = HashSet::new();
        for (i, display) in displays.iter().enumerate() {
            valid_rect(display.bounds)?;
            if !ids.insert(display.id.0.clone()) {
                return Err(InputError::Invalid("duplicate local display ID".into()));
            }
            if displays[..i]
                .iter()
                .any(|d| overlaps(d.bounds, display.bounds))
            {
                return Err(InputError::Invalid(
                    "overlapping or mirrored displays cannot be routed independently".into(),
                ));
            }
        }
        let mut mapped = HashMap::new();
        for assignment in assignments {
            if !ids.contains(&assignment.local_display_id) {
                return Err(InputError::Invalid(
                    "assignment refers to a disconnected display".into(),
                ));
            }
            let target = &assignment.target;
            if target.device_id.is_empty()
                || target.device_id.len() > 256
                || target.display_id.is_empty()
                || target.display_id.len() > 256
            {
                return Err(InputError::Invalid(
                    "invalid remote device or display ID".into(),
                ));
            }
            valid_size(target.size)?;
            if mapped
                .insert(assignment.local_display_id, assignment.target)
                .is_some()
            {
                return Err(InputError::Invalid("duplicate monitor assignment".into()));
            }
        }
        Ok(Self {
            displays,
            assignments: mapped,
        })
    }

    pub fn displays(&self) -> &[Display] {
        &self.displays
    }
    pub fn target(&self, id: &str) -> Option<&RemoteTarget> {
        self.assignments.get(id)
    }
    pub fn at(&self, point: Point) -> Option<&Display> {
        self.displays.iter().find(|d| contains(d.bounds, point))
    }

    /// Clamp gaps and off-desktop positions to the nearest physical display.
    pub fn nearest(&self, point: Point) -> Option<Point> {
        self.displays
            .iter()
            .map(|d| {
                let r = d.bounds;
                let p = Point {
                    x: i64::from(point.x).clamp(i64::from(r.x), last(r.x, r.width)) as i32,
                    y: i64::from(point.y).clamp(i64::from(r.y), last(r.y, r.height)) as i32,
                };
                let dx = i128::from(point.x) - i128::from(p.x);
                let dy = i128::from(point.y) - i128::from(p.y);
                (dx * dx + dy * dy, p)
            })
            .min_by_key(|(distance, _)| *distance)
            .map(|(_, p)| p)
    }
}

#[cfg(test)]
pub(crate) fn test_display(id: &str, x: i32, y: i32, width: u32, height: u32) -> Display {
    Display {
        id: crate::DisplayId(id.into()),
        name: id.into(),
        size: Size { width, height },
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        refresh_hz: None,
        adapter: "test".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints_negative_origins_and_mixed_sizes() {
        let r = Rect {
            x: -2560,
            y: -1440,
            width: 2560,
            height: 1440,
        };
        assert_eq!(
            normalize(r, Point { x: -2560, y: -1440 }).unwrap(),
            NormalizedPoint { x: 0, y: 0 }
        );
        assert_eq!(
            normalize(r, Point { x: -1, y: -1 }).unwrap(),
            NormalizedPoint { x: 65535, y: 65535 }
        );
        let p = Point { x: -1234, y: -789 };
        assert_eq!(denormalize(r, normalize(r, p).unwrap()).unwrap(), p);
        assert_eq!(
            denormalize(
                Rect {
                    x: -1,
                    y: 5,
                    width: 1,
                    height: 1
                },
                NormalizedPoint { x: 65535, y: 65535 }
            )
            .unwrap(),
            Point { x: -1, y: 5 }
        );
    }
    #[test]
    fn vertical_layout_gaps_and_overlap() {
        let layout = MonitorLayout::new(
            vec![
                test_display("a", 0, 0, 1920, 1080),
                test_display("b", 0, -1440, 2560, 1440),
            ],
            vec![],
        )
        .unwrap();
        assert_eq!(layout.at(Point { x: 2500, y: -1 }).unwrap().id.0, "b");
        assert_eq!(
            layout.nearest(Point { x: 2200, y: 100 }).unwrap(),
            Point { x: 2200, y: -1 }
        );
        assert!(
            MonitorLayout::new(
                vec![
                    test_display("a", 0, 0, 10, 10),
                    test_display("b", 5, 0, 10, 10)
                ],
                vec![]
            )
            .is_err()
        );
    }
}
