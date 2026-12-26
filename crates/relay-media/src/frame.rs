use crate::{MediaError, Result};
use bytes::{Bytes, BytesMut};
use std::{sync::Arc, time::Duration};

/// Session-relative monotonic presentation time. It is not a wall-clock time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MediaTime(pub u64);

impl MediaTime {
    pub fn from_duration(duration: Duration) -> Self {
        Self(duration.as_micros().min(u128::from(u64::MAX)) as u64)
    }

    pub fn as_duration(self) -> Duration {
        Duration::from_micros(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let size = Self { width, height };
        size.bgra_len()?;
        Ok(size)
    }

    pub fn bgra_len(self) -> Result<usize> {
        if self.width == 0 || self.height == 0 || self.width > 8192 || self.height > 8192 {
            return Err(MediaError::InvalidConfig(format!(
                "invalid frame size {}x{}",
                self.width, self.height
            )));
        }
        Ok(self.width as usize * self.height as usize * 4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShapeKind {
    /// BGRA pixels with alpha.
    Color,
    /// BGRA pixels whose alpha selects replace (0) or XOR (255).
    MaskedColor,
    /// Two packed 1-bit planes, AND followed by XOR.
    Monochrome,
}

#[derive(Clone, Debug)]
pub struct CursorShape {
    pub kind: CursorShapeKind,
    pub size: Size,
    pub pitch: usize,
    pub hotspot: (u32, u32),
    pub bytes: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct Cursor {
    /// Top-left position of the shape in display coordinates.
    pub x: i32,
    pub y: i32,
    pub visible: bool,
    pub shape: Option<Arc<CursorShape>>,
}

/// Tightly packed, top-down BGRA8 in CPU memory. Alpha is opaque for capture.
#[derive(Clone, Debug)]
pub struct RawFrame {
    pub size: Size,
    pub sequence: u64,
    pub timestamp: MediaTime,
    pub pixels: Bytes,
    pub cursor: Option<Cursor>,
    pub dirty_rects: Vec<Rect>,
    /// Time spent making an acquired surface available in CPU memory, when measurable.
    pub capture_latency: Option<Duration>,
    /// Time from the OS presentation timestamp to CPU availability, when available.
    pub source_age: Option<Duration>,
    /// Updates accumulated by the capture API before this surface was acquired.
    pub source_frames_skipped: u32,
    /// Protected desktop content may have been blacked out by the OS.
    pub protected_content_masked: bool,
}

impl RawFrame {
    pub fn new(
        size: Size,
        sequence: u64,
        timestamp: MediaTime,
        pixels: impl Into<Bytes>,
    ) -> Result<Self> {
        let pixels = pixels.into();
        if pixels.len() != size.bgra_len()? {
            return Err(MediaError::InvalidConfig(
                "BGRA buffer length does not match size".into(),
            ));
        }
        Ok(Self {
            size,
            sequence,
            timestamp,
            pixels,
            cursor: None,
            dirty_rects: Vec::new(),
            capture_latency: None,
            source_age: None,
            source_frames_skipped: 0,
            protected_content_masked: false,
        })
    }

    /// Composite a separately reported cursor for consumers that cannot render it independently.
    pub fn with_cursor_composited(mut self) -> Self {
        let Some(cursor) = self.cursor.take().filter(|cursor| cursor.visible) else {
            return self;
        };
        let Some(shape) = cursor.shape else {
            return self;
        };
        let source = std::mem::take(&mut self.pixels);
        let mut pixels = source
            .try_into_mut()
            .unwrap_or_else(|shared| BytesMut::from(shared.as_ref()));
        for sy in 0..shape.size.height as usize {
            for sx in 0..shape.size.width as usize {
                let x = cursor.x as i64 + sx as i64;
                let y = cursor.y as i64 + sy as i64;
                if x < 0
                    || y < 0
                    || x >= i64::from(self.size.width)
                    || y >= i64::from(self.size.height)
                {
                    continue;
                }
                let dst = (y as usize * self.size.width as usize + x as usize) * 4;
                match shape.kind {
                    CursorShapeKind::Color | CursorShapeKind::MaskedColor => {
                        let src = sy * shape.pitch + sx * 4;
                        let Some(p) = shape.bytes.get(src..src + 4) else {
                            continue;
                        };
                        for c in 0..3 {
                            pixels[dst + c] = match shape.kind {
                                CursorShapeKind::MaskedColor if p[3] == 255 => {
                                    pixels[dst + c] ^ p[c]
                                }
                                CursorShapeKind::MaskedColor => p[c],
                                _ => {
                                    let a = u32::from(p[3]);
                                    ((u32::from(p[c]) * a
                                        + u32::from(pixels[dst + c]) * (255 - a)
                                        + 127)
                                        / 255) as u8
                                }
                            };
                        }
                    }
                    CursorShapeKind::Monochrome => {
                        let offset = sy * shape.pitch + sx / 8;
                        let xor_offset = offset + shape.size.height as usize * shape.pitch;
                        let (Some(and), Some(xor)) =
                            (shape.bytes.get(offset), shape.bytes.get(xor_offset))
                        else {
                            continue;
                        };
                        let bit = 0x80 >> (sx % 8);
                        for c in 0..3 {
                            let a = if and & bit != 0 { pixels[dst + c] } else { 0 };
                            pixels[dst + c] = a ^ if xor & bit != 0 { 255 } else { 0 };
                        }
                    }
                }
            }
        }
        self.pixels = pixels.freeze();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_buffers_and_timestamps() {
        assert!(Size::new(0, 2).is_err());
        assert!(Size::new(8193, 1).is_err());
        let size = Size::new(2, 2).unwrap();
        assert!(RawFrame::new(size, 0, MediaTime(0), vec![0; 15]).is_err());
        assert_eq!(
            MediaTime::from_duration(Duration::from_millis(12)).0,
            12_000
        );
    }

    #[test]
    fn clips_cursor_and_composites() {
        let mut frame =
            RawFrame::new(Size::new(2, 1).unwrap(), 0, MediaTime(0), vec![0; 8]).unwrap();
        frame.cursor = Some(Cursor {
            x: -1,
            y: 0,
            visible: true,
            shape: Some(Arc::new(CursorShape {
                kind: CursorShapeKind::Color,
                size: Size::new(2, 1).unwrap(),
                pitch: 8,
                hotspot: (0, 0),
                bytes: vec![0, 0, 0, 0, 20, 40, 60, 255].into(),
            })),
        });
        let frame = frame.with_cursor_composited();
        assert_eq!(&frame.pixels[..3], &[20, 40, 60]);
        assert!(frame.cursor.is_none());
    }
}
