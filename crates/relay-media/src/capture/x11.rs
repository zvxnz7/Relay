use super::{CaptureSession, Display, DisplayId};
use crate::{
    Cursor, CursorShape, CursorShapeKind, MediaError, MediaTime, RawFrame, Rect, Result, Size,
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event, damage, randr, xfixes,
        xproto::{self, ConnectionExt as _},
    },
    rust_connection::RustConnection,
};

fn xerr(error: impl std::fmt::Display) -> MediaError {
    MediaError::Capture(format!("X11: {error}"))
}

fn connect() -> Result<(RustConnection, usize)> {
    x11rb::connect(None).map_err(xerr)
}

fn xwayland_error() -> MediaError {
    MediaError::Unsupported(
        "Xwayland cannot capture the compositor desktop; use open_wayland_capture".into(),
    )
}

fn outputs(conn: &RustConnection, root: u32) -> Result<Vec<Display>> {
    let resources = randr::get_screen_resources_current(conn, root)
        .map_err(xerr)?
        .reply()
        .map_err(xerr)?;
    let mut displays = Vec::new();
    for output in resources.outputs {
        let info = randr::get_output_info(conn, output, resources.config_timestamp)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        if info.connection != randr::Connection::CONNECTED || info.crtc == 0 {
            continue;
        }
        let crtc = randr::get_crtc_info(conn, info.crtc, resources.config_timestamp)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        if crtc.width == 0 || crtc.height == 0 {
            continue;
        }
        let refresh_hz = resources
            .modes
            .iter()
            .find(|mode| mode.id == crtc.mode)
            .filter(|mode| mode.htotal != 0 && mode.vtotal != 0 && mode.dot_clock != 0)
            .map(|mode| {
                f64::from(mode.dot_clock) / f64::from(mode.htotal) / f64::from(mode.vtotal)
            });
        let width = u32::from(crtc.width);
        let height = u32::from(crtc.height);
        displays.push(Display {
            id: DisplayId(format!("x11:{output}")),
            name: String::from_utf8_lossy(&info.name).into_owned(),
            size: Size { width, height },
            bounds: Rect {
                x: i32::from(crtc.x),
                y: i32::from(crtc.y),
                width,
                height,
            },
            refresh_hz,
            adapter: "X11 root window".into(),
        });
    }
    Ok(displays)
}

pub(super) fn enumerate() -> Result<Vec<Display>> {
    if std::env::var("XDG_SESSION_TYPE").is_ok_and(|v| v == "wayland") {
        return Err(MediaError::Unsupported(
            "Wayland requires the screen selection portal; use open_wayland_capture".into(),
        ));
    }
    let (conn, screen) = connect()?;
    let displays = outputs(&conn, conn.setup().roots[screen].root)?;
    if !displays.is_empty() && displays.iter().all(|d| d.name.starts_with("XWAYLAND")) {
        return Err(xwayland_error());
    }
    Ok(displays)
}

/// Retain a pristine image only during a cursor-only interval. A freshly
/// damaged image can then be composited in place by the caller.
#[derive(Default)]
struct FrameCache {
    initialized: bool,
    cursor_image: Option<RawFrame>,
}

impl FrameCache {
    fn needs_initial_image(&self) -> bool {
        !self.initialized
    }

    fn screen_updated(&mut self) {
        self.initialized = true;
        self.cursor_image = None;
    }

    fn cursor_image(&self) -> Option<RawFrame> {
        self.cursor_image.clone()
    }

    fn remember_cursor_image(&mut self, frame: &RawFrame) {
        self.cursor_image = Some(frame.clone());
    }
}

pub(super) struct Session {
    conn: RustConnection,
    root: u32,
    damage: u32,
    display: Display,
    started: Instant,
    sequence: u64,
    cache: FrameCache,
    cursor: Option<Cursor>,
    stopped: bool,
}

impl Session {
    pub(super) fn open(id: &DisplayId) -> Result<Self> {
        let (conn, screen) = connect()?;
        let root = conn.setup().roots[screen].root;
        let display = outputs(&conn, root)?
            .into_iter()
            .find(|d| &d.id == id)
            .ok_or_else(|| {
                MediaError::Capture(format!("X11 display {} is no longer attached", id.0))
            })?;
        if display.name.starts_with("XWAYLAND") {
            return Err(xwayland_error());
        }
        damage::query_version(&conn, 1, 1)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        randr::query_version(&conn, 1, 3)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        xfixes::query_version(&conn, 5, 0)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        let damage = conn.generate_id().map_err(xerr)?;
        damage::create(&conn, damage, root, damage::ReportLevel::NON_EMPTY)
            .map_err(xerr)?
            .check()
            .map_err(xerr)?;
        randr::select_input(
            &conn,
            root,
            randr::NotifyMask::SCREEN_CHANGE
                | randr::NotifyMask::CRTC_CHANGE
                | randr::NotifyMask::OUTPUT_CHANGE,
        )
        .map_err(xerr)?
        .check()
        .map_err(xerr)?;
        xfixes::select_cursor_input(&conn, root, xfixes::CursorNotifyMask::DISPLAY_CURSOR)
            .map_err(xerr)?
            .check()
            .map_err(xerr)?;
        conn.flush().map_err(xerr)?;
        let mut session = Self {
            conn,
            root,
            damage,
            display,
            started: Instant::now(),
            sequence: 0,
            cache: FrameCache::default(),
            cursor: None,
            stopped: false,
        };
        session.update_cursor(true)?;
        Ok(session)
    }

    fn update_cursor(&mut self, shape_changed: bool) -> Result<bool> {
        let previous = self.cursor.as_ref().map(|c| (c.x, c.y, c.visible));
        let pointer = self
            .conn
            .query_pointer(self.root)
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        let shape = if shape_changed || self.cursor.is_none() {
            let image = xfixes::get_cursor_image(&self.conn)
                .map_err(xerr)?
                .reply()
                .map_err(xerr)?;
            let bytes: Vec<u8> = image
                .cursor_image
                .iter()
                .flat_map(|argb| {
                    [
                        *argb as u8,
                        (*argb >> 8) as u8,
                        (*argb >> 16) as u8,
                        (*argb >> 24) as u8,
                    ]
                })
                .collect();
            Some(Arc::new(CursorShape {
                kind: CursorShapeKind::Color,
                size: Size {
                    width: u32::from(image.width),
                    height: u32::from(image.height),
                },
                pitch: usize::from(image.width) * 4,
                hotspot: (u32::from(image.xhot), u32::from(image.yhot)),
                bytes: bytes.into(),
            }))
        } else {
            self.cursor.as_ref().and_then(|c| c.shape.clone())
        };
        let (hot_x, hot_y) = shape.as_ref().map_or((0, 0), |s| s.hotspot);
        let x = i32::from(pointer.root_x) - self.display.bounds.x - hot_x as i32;
        let y = i32::from(pointer.root_y) - self.display.bounds.y - hot_y as i32;
        let visible = pointer.same_screen
            && x < self.display.size.width as i32
            && y < self.display.size.height as i32
            && x + shape.as_ref().map_or(0, |s| s.size.width as i32) > 0
            && y + shape.as_ref().map_or(0, |s| s.size.height as i32) > 0;
        self.cursor = Some(Cursor {
            x,
            y,
            visible,
            shape,
        });
        Ok(shape_changed || previous != Some((x, y, visible)))
    }

    fn read_frame(&self) -> Result<RawFrame> {
        let acquired = Instant::now();
        let mut frame = RawFrame::new(
            self.display.size,
            self.sequence,
            MediaTime::default(),
            self.image()?,
        )?;
        frame.capture_latency = Some(acquired.elapsed());
        Ok(frame)
    }

    fn image(&self) -> Result<Vec<u8>> {
        let r = self.display.bounds;
        let x = i16::try_from(r.x).map_err(xerr)?;
        let y = i16::try_from(r.y).map_err(xerr)?;
        let width = u16::try_from(r.width).map_err(xerr)?;
        let height = u16::try_from(r.height).map_err(xerr)?;
        let reply = self
            .conn
            .get_image(
                xproto::ImageFormat::Z_PIXMAP,
                self.root,
                x,
                y,
                width,
                height,
                u32::MAX,
            )
            .map_err(xerr)?
            .reply()
            .map_err(xerr)?;
        let setup = self.conn.setup();
        let screen = setup
            .roots
            .iter()
            .find(|s| s.root == self.root)
            .ok_or_else(|| xerr("root missing"))?;
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == screen.root_visual)
            .ok_or_else(|| xerr("root visual missing"))?;
        let format = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == reply.depth)
            .ok_or_else(|| xerr("pixmap format missing"))?;
        let bpp = usize::from(format.bits_per_pixel);
        if !matches!(bpp, 16 | 24 | 32) || format.scanline_pad == 0 {
            return Err(xerr("unsupported root pixel format"));
        }
        let stride = (usize::from(width) * bpp).div_ceil(usize::from(format.scanline_pad))
            * usize::from(format.scanline_pad)
            / 8;
        let little = setup.image_byte_order == xproto::ImageOrder::LSB_FIRST;
        normalize_image(
            reply.data,
            self.display.size,
            stride,
            bpp,
            little,
            [visual.blue_mask, visual.green_mask, visual.red_mask],
        )
    }
}

/// Convert an X11 ZPixmap to tightly packed, opaque BGRA. The usual 32-bit
/// TrueColor layout already has the desired byte order, so reuse the X11
/// reply allocation instead of allocating and converting another full image.
fn normalize_image(
    mut data: Vec<u8>,
    size: Size,
    stride: usize,
    bpp: usize,
    little: bool,
    masks: [u32; 3],
) -> Result<Vec<u8>> {
    let output_len = size.bgra_len()?;
    let bytes_per_pixel = match bpp {
        16 | 24 | 32 => bpp / 8,
        _ => return Err(xerr("unsupported root pixel format")),
    };
    let width = size.width as usize;
    let height = size.height as usize;
    let row_bytes = width * bytes_per_pixel;
    let input_len = stride
        .checked_mul(height)
        .ok_or_else(|| xerr("image size overflow"))?;
    if stride < row_bytes || data.len() < input_len {
        return Err(xerr("truncated image"));
    }

    if bpp == 32 && little && masks == [0x0000_00ff, 0x0000_ff00, 0x00ff_0000] {
        let packed_stride = width * 4;
        if stride != packed_stride {
            for row in 1..height {
                let start = row * stride;
                data.copy_within(start..start + packed_stride, row * packed_stride);
            }
        }
        data.truncate(output_len);
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        return Ok(data);
    }

    let mut out = vec![0; output_len];
    for row in 0..height {
        for col in 0..width {
            let offset = row * stride + col * bytes_per_pixel;
            let source = &data[offset..offset + bytes_per_pixel];
            let value = if little {
                source
                    .iter()
                    .enumerate()
                    .fold(0u32, |v, (i, b)| v | (u32::from(*b) << (8 * i)))
            } else {
                source.iter().fold(0u32, |v, b| (v << 8) | u32::from(*b))
            };
            let dst = (row * width + col) * 4;
            out[dst..dst + 4].copy_from_slice(&[
                channel(value, masks[0]),
                channel(value, masks[1]),
                channel(value, masks[2]),
                255,
            ]);
        }
    }
    Ok(out)
}

fn channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    (((u64::from((value & mask) >> shift) * 255) + u64::from(max / 2)) / u64::from(max)) as u8
}

impl CaptureSession for Session {
    fn next_frame(&mut self, timeout: Duration) -> Result<Option<RawFrame>> {
        if self.stopped {
            return Err(MediaError::Closed);
        }
        let deadline = Instant::now() + timeout;
        let mut changed = self.cache.needs_initial_image();
        let mut shape_changed = false;
        loop {
            while let Some(event) = self.conn.poll_for_event().map_err(xerr)? {
                match event {
                    Event::DamageNotify(e) if e.damage == self.damage => {
                        changed = true;
                        damage::subtract(&self.conn, self.damage, 0u32, 0u32).map_err(xerr)?;
                    }
                    Event::RandrNotify(_) | Event::RandrScreenChangeNotify(_) => {
                        let updated = outputs(&self.conn, self.root)?
                            .into_iter()
                            .find(|d| d.id == self.display.id)
                            .ok_or_else(|| xerr("selected output disconnected"))?;
                        self.display = updated;
                        changed = true;
                    }
                    Event::XfixesCursorNotify(_) => {
                        shape_changed = true;
                    }
                    Event::Error(e) => return Err(xerr(format!("{e:?}"))),
                    _ => {}
                }
            }
            let cursor_changed = self.update_cursor(shape_changed)?;
            if changed || cursor_changed {
                let mut frame = if changed {
                    let frame = self.read_frame()?;
                    self.cache.screen_updated();
                    frame
                } else if let Some(frame) = self.cache.cursor_image() {
                    frame
                } else {
                    // A cursor-only update needs a pristine image for future
                    // cursor moves. Acquire it once, then reuse it until damage.
                    let frame = self.read_frame()?;
                    self.cache.remember_cursor_image(&frame);
                    frame
                };
                frame.sequence = self.sequence;
                frame.timestamp = MediaTime::from_duration(self.started.elapsed());
                frame.cursor = self.cursor.clone();
                self.sequence += 1;
                self.conn.flush().map_err(xerr)?;
                return Ok(Some(frame));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(
                Duration::from_millis(5).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }

    fn stop(&mut self) {
        if !self.stopped {
            self.stopped = true;
            let _ = damage::destroy(&self.conn, self.damage);
            let _ = self.conn.flush();
            self.cache = FrameCache::default();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retains_only_cursor_interval_images() {
        let size = Size::new(2, 2).unwrap();
        let frame = || RawFrame::new(size, 0, MediaTime(0), vec![0; 16]).unwrap();
        let mut cache = FrameCache::default();
        assert!(cache.needs_initial_image());
        cache.screen_updated();
        assert!(!cache.needs_initial_image());
        assert!(cache.cursor_image().is_none());
        assert!(frame().pixels.try_into_mut().is_ok());

        let cursor_frame = frame();
        let address = cursor_frame.pixels.as_ptr();
        cache.remember_cursor_image(&cursor_frame);
        drop(cursor_frame);
        assert_eq!(cache.cursor_image().unwrap().pixels.as_ptr(), address);
        cache.screen_updated();
        assert!(cache.cursor_image().is_none());
        assert!(frame().pixels.try_into_mut().is_ok());
    }

    #[test]
    fn scales_visual_masks() {
        assert_eq!(channel(0xf800, 0xf800), 255);
        assert_eq!(channel(0x07e0, 0x07e0), 255);
        assert_eq!(channel(0, 0), 0);
    }

    #[test]
    fn packed_bgra_reuses_reply_and_makes_alpha_opaque() {
        let pixels = vec![1, 2, 3, 0, 4, 5, 6, 42];
        let allocation = pixels.as_ptr();
        let normalized = normalize_image(
            pixels,
            Size::new(2, 1).unwrap(),
            8,
            32,
            true,
            [0xff, 0xff00, 0xff0000],
        )
        .unwrap();
        assert_eq!(normalized.as_ptr(), allocation);
        assert_eq!(normalized, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn packed_bgra_removes_row_padding_in_place() {
        let pixels = vec![1, 2, 3, 0, 7, 7, 7, 7, 4, 5, 6, 0, 8, 8, 8, 8];
        let allocation = pixels.as_ptr();
        let normalized = normalize_image(
            pixels,
            Size::new(1, 2).unwrap(),
            8,
            32,
            true,
            [0xff, 0xff00, 0xff0000],
        )
        .unwrap();
        assert_eq!(normalized.as_ptr(), allocation);
        assert_eq!(normalized, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn converts_other_visuals_and_rejects_truncated_rows() {
        let size = Size::new(1, 1).unwrap();
        assert_eq!(
            normalize_image(vec![0x1f, 0xf8], size, 2, 16, true, [0x1f, 0x7e0, 0xf800]).unwrap(),
            [255, 0, 255, 255]
        );
        assert_eq!(
            normalize_image(
                vec![0x12, 0x34, 0x56],
                size,
                3,
                24,
                false,
                [0xff, 0xff00, 0xff0000]
            )
            .unwrap(),
            [0x56, 0x34, 0x12, 255]
        );
        assert!(normalize_image(vec![0; 3], size, 4, 32, true, [0xff, 0xff00, 0xff0000]).is_err());
        assert!(normalize_image(vec![0; 4], size, 3, 32, true, [0xff, 0xff00, 0xff0000]).is_err());
    }
}
