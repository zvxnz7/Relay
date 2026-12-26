use crate::{RenderError, Result};
use relay_input::{NormalizedPoint, Point, Rect, Size, normalize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleMode {
    #[default]
    Fit,
    Fill,
    Stretch,
    OneToOne,
}

/// Source crop and destination rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub frame: Size,
    pub client: Size,
    pub source: Rect,
    pub destination: Rect,
}

impl Viewport {
    pub fn new(frame: Size, client: Size, mode: ScaleMode) -> Result<Self> {
        frame.bgra_len()?;
        client.bgra_len()?;
        let full = |s: Size| Rect {
            x: 0,
            y: 0,
            width: s.width,
            height: s.height,
        };
        let mut source = full(frame);
        let mut destination = full(client);
        let sw = u64::from(frame.width);
        let sh = u64::from(frame.height);
        let cw = u64::from(client.width);
        let ch = u64::from(client.height);
        match mode {
            ScaleMode::Fit => {
                let (w, h) = if sw * ch > sh * cw {
                    (cw, (sh * cw / sw).max(1))
                } else {
                    ((sw * ch / sh).max(1), ch)
                };
                destination = Rect {
                    x: ((cw - w) / 2) as i32,
                    y: ((ch - h) / 2) as i32,
                    width: w as u32,
                    height: h as u32,
                };
            }
            ScaleMode::Fill => {
                let (w, h) = if sw * ch > sh * cw {
                    ((sh * cw / ch).max(1), sh)
                } else {
                    (sw, (sw * ch / cw).max(1))
                };
                source = Rect {
                    x: ((sw - w) / 2) as i32,
                    y: ((sh - h) / 2) as i32,
                    width: w as u32,
                    height: h as u32,
                };
            }
            ScaleMode::OneToOne => {
                let (w, h) = (sw.min(cw), sh.min(ch));
                source = Rect {
                    x: ((sw - w) / 2) as i32,
                    y: ((sh - h) / 2) as i32,
                    width: w as u32,
                    height: h as u32,
                };
                destination = Rect {
                    x: ((cw - w) / 2) as i32,
                    y: ((ch - h) / 2) as i32,
                    width: w as u32,
                    height: h as u32,
                };
            }
            ScaleMode::Stretch => {}
        }
        Ok(Self {
            frame,
            client,
            source,
            destination,
        })
    }

    /// Map a client point to a remote normalized position. Letterbox pixels
    /// have no remote coordinate.
    pub fn map(&self, p: Point) -> Result<Option<NormalizedPoint>> {
        let d = self.destination;
        let x = i64::from(p.x) - i64::from(d.x);
        let y = i64::from(p.y) - i64::from(d.y);
        if x < 0 || y < 0 || x >= i64::from(d.width) || y >= i64::from(d.height) {
            return Ok(None);
        }
        let s = self.source;
        let axis = |position: i64, source: u32, dest: u32| {
            if dest <= 1 {
                0
            } else {
                (position * i64::from(source - 1) + i64::from(dest - 1) / 2) / i64::from(dest - 1)
            }
        };
        let p = Point {
            x: s.x + axis(x, s.width, d.width) as i32,
            y: s.y + axis(y, s.height, d.height) as i32,
        };
        let rect = Rect {
            x: 0,
            y: 0,
            width: self.frame.width,
            height: self.frame.height,
        };
        Ok(Some(normalize(rect, p)?))
    }

    /// Convert a remote pixel coordinate into client coordinates for cursor
    /// display. Cropped pixels are outside the view.
    pub fn project(&self, p: Point) -> Option<Point> {
        let s = self.source;
        let x = i64::from(p.x) - i64::from(s.x);
        let y = i64::from(p.y) - i64::from(s.y);
        if x < 0 || y < 0 || x >= i64::from(s.width) || y >= i64::from(s.height) {
            return None;
        }
        let d = self.destination;
        Some(Point {
            x: d.x + (x * i64::from(d.width) / i64::from(s.width)) as i32,
            y: d.y + (y * i64::from(d.height) / i64::from(s.height)) as i32,
        })
    }
}

pub(crate) fn checked_client(width: u32, height: u32) -> Result<Size> {
    Size::new(width, height).map_err(|e| RenderError::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }
    #[test]
    fn fit_maps_only_image_and_preserves_aspect() {
        let v = Viewport::new(size(1920, 1080), size(1920, 1200), ScaleMode::Fit).unwrap();
        assert_eq!(
            v.destination,
            Rect {
                x: 0,
                y: 60,
                width: 1920,
                height: 1080
            }
        );
        assert_eq!(v.map(Point { x: 0, y: 59 }).unwrap(), None);
        assert_eq!(v.map(Point { x: 0, y: 60 }).unwrap().unwrap().x, 0);
        assert_eq!(v.map(Point { x: 1919, y: 1139 }).unwrap().unwrap().x, 65535);
        assert_eq!(v.project(Point { x: 0, y: 0 }), Some(Point { x: 0, y: 60 }));
    }
    #[test]
    fn fill_and_one_to_one_crop() {
        let fill = Viewport::new(size(1920, 1080), size(1000, 1000), ScaleMode::Fill).unwrap();
        assert_eq!(
            fill.source,
            Rect {
                x: 420,
                y: 0,
                width: 1080,
                height: 1080
            }
        );
        assert!(fill.project(Point { x: 0, y: 0 }).is_none());
        let one = Viewport::new(size(1920, 1080), size(1000, 800), ScaleMode::OneToOne).unwrap();
        assert_eq!(one.source.x, 460);
        assert!(Viewport::new(size(0, 1), size(1, 1), ScaleMode::Fit).is_err());
    }
}
