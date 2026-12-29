//! X11 presentation using a reusable native ZPixmap. Wayland sessions can use
//! XWayland when available. Hardware decoder surfaces are downloaded by media.
use super::{CursorView, RenderConfig, WindowMode};
use crate::{Presentation, RenderError, Result, Viewport, geometry::checked_client, overlay};
use relay_media::{RawFrame, Rect, Size};
use std::time::Instant;
use x11rb::{
    COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT,
    connection::{Connection, RequestConnection},
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

fn native(operation: &str, e: impl std::fmt::Display) -> RenderError {
    RenderError::Native(format!("{operation}: {e}"))
}

pub struct NativeRenderer {
    conn: RustConnection,
    root: Window,
    window: Window,
    gc: Gcontext,
    delete: Atom,
    protocols: Atom,
    config: RenderConfig,
    client: Size,
    pixels: Vec<u8>,
    overlay: Option<String>,
    open: bool,
}

impl NativeRenderer {
    pub fn open(config: RenderConfig) -> Result<Self> {
        let (conn, screen_index) =
            RustConnection::connect(None).map_err(|e| native("connect X11", e))?;
        let setup = conn.setup();
        let screen = &setup.roots[screen_index];
        let visual = screen
            .allowed_depths
            .iter()
            .find(|d| d.depth == screen.root_depth)
            .and_then(|d| d.visuals.iter().find(|v| v.visual_id == screen.root_visual))
            .ok_or_else(|| native("inspect X11 visual", "missing root visual"))?;
        let format = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == screen.root_depth)
            .ok_or_else(|| native("inspect X11 pixel format", "missing root format"))?;
        if setup.image_byte_order != ImageOrder::LSB_FIRST
            || format.bits_per_pixel != 32
            || visual.red_mask != 0xff0000
            || visual.green_mask != 0xff00
            || visual.blue_mask != 0xff
        {
            return Err(RenderError::Invalid(
                "X11 renderer requires a little-endian 32-bit TrueColor visual".into(),
            ));
        }
        let root = screen.root;
        let bounds = config.destination.bounds;
        let size = match config.mode {
            WindowMode::Borderless => Size {
                width: bounds.width,
                height: bounds.height,
            },
            WindowMode::Windowed => config.window_size.unwrap_or(Size {
                width: bounds.width.min(1280),
                height: bounds.height.min(720),
            }),
        };
        size.bgra_len()?;
        let x = i16::try_from(
            bounds
                .x
                .saturating_add(((bounds.width as i64 - i64::from(size.width)).max(0) / 2) as i32),
        )
        .map_err(|_| RenderError::Invalid("X11 window position outside protocol range".into()))?;
        let y = i16::try_from(
            bounds.y.saturating_add(
                ((bounds.height as i64 - i64::from(size.height)).max(0) / 2) as i32,
            ),
        )
        .map_err(|_| RenderError::Invalid("X11 window position outside protocol range".into()))?;
        let window = conn
            .generate_id()
            .map_err(|e| native("allocate X11 window", e))?;
        let aux = CreateWindowAux::new()
            .background_pixel(0)
            .override_redirect(u32::from(config.mode == WindowMode::Borderless))
            .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY);
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            root,
            x,
            y,
            size.width as u16,
            size.height as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            COPY_FROM_PARENT,
            &aux,
        )
        .map_err(|e| native("create X11 window", e))?
        .check()
        .map_err(|e| native("create X11 window", e))?;
        let intern = |name: &[u8]| -> Result<Atom> {
            Ok(conn
                .intern_atom(false, name)
                .map_err(|e| native("intern X11 atom", e))?
                .reply()
                .map_err(|e| native("read X11 atom", e))?
                .atom)
        };
        let protocols = intern(b"WM_PROTOCOLS")?;
        let delete = intern(b"WM_DELETE_WINDOW")?;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            protocols,
            AtomEnum::ATOM,
            &[delete],
        )
        .map_err(|e| native("set window protocol", e))?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            config.title.as_bytes(),
        )
        .map_err(|e| native("set window title", e))?;
        let gc = conn
            .generate_id()
            .map_err(|e| native("allocate X11 graphics context", e))?;
        conn.create_gc(gc, window, &CreateGCAux::new().foreground(0xffffff))
            .map_err(|e| native("create X11 graphics context", e))?;
        conn.map_window(window)
            .map_err(|e| native("show X11 window", e))?;
        conn.flush().map_err(|e| native("flush X11", e))?;
        Ok(Self {
            conn,
            root,
            window,
            gc,
            delete,
            protocols,
            config,
            client: size,
            pixels: Vec::new(),
            overlay: None,
            open: true,
        })
    }

    pub fn poll(&mut self) -> Result<bool> {
        while let Some(event) = self
            .conn
            .poll_for_event()
            .map_err(|e| native("poll X11 events", e))?
        {
            match event {
                Event::ClientMessage(e)
                    if e.window == self.window
                        && e.type_ == self.protocols
                        && e.data.as_data32()[0] == self.delete =>
                {
                    self.open = false
                }
                Event::DestroyNotify(e) if e.window == self.window => self.open = false,
                Event::ConfigureNotify(e)
                    if e.window == self.window && e.width > 0 && e.height > 0 =>
                {
                    self.client = checked_client(u32::from(e.width), u32::from(e.height))?;
                }
                _ => {}
            }
        }
        Ok(self.open)
    }

    pub fn client_bounds(&self) -> Result<Rect> {
        let reply = self
            .conn
            .translate_coordinates(self.window, self.root, 0, 0)
            .map_err(|e| native("translate X11 coordinates", e))?
            .reply()
            .map_err(|e| native("read X11 coordinates", e))?;
        Ok(Rect {
            x: i32::from(reply.dst_x),
            y: i32::from(reply.dst_y),
            width: self.client.width,
            height: self.client.height,
        })
    }

    pub fn set_overlay(&mut self, text: Option<&str>) {
        self.overlay = text.map(str::to_owned);
    }
    pub fn set_scaling(&mut self, mode: crate::ScaleMode) {
        self.config.scaling = mode;
    }

    /// X11 does not use a waitable swap chain.
    pub fn try_present(&mut self, frame: &RawFrame) -> Result<Option<Presentation>> {
        self.present(frame, None).map(Some)
    }

    pub fn present(
        &mut self,
        frame: &RawFrame,
        cursor: Option<CursorView<'_>>,
    ) -> Result<Presentation> {
        let start = Instant::now();
        if !self.open {
            return Err(RenderError::Closed);
        }
        if frame.pixels.len() != frame.size.bgra_len()? {
            return Err(RenderError::Invalid("invalid BGRA frame".into()));
        }
        let view = Viewport::new(frame.size, self.client, self.config.scaling)?;
        let len = self.client.bgra_len()?;
        if self.pixels.len() != len {
            self.pixels.resize(len, 0);
        }
        // A monitor-sized frame needs neither resampling nor letterboxing.
        if self.client == frame.size {
            self.pixels.copy_from_slice(&frame.pixels);
        } else {
            self.pixels.fill(0);
            let d = view.destination;
            let s = view.source;
            for y in 0..d.height as usize {
                let sy = s.y as usize + y * s.height as usize / d.height as usize;
                for x in 0..d.width as usize {
                    let sx = s.x as usize + x * s.width as usize / d.width as usize;
                    let src = (sy * frame.size.width as usize + sx) * 4;
                    let dst =
                        ((y + d.y as usize) * self.client.width as usize + x + d.x as usize) * 4;
                    self.pixels[dst..dst + 4].copy_from_slice(&frame.pixels[src..src + 4]);
                }
            }
        }
        if let Some(cursor) = cursor
            && let Some((src, dst)) = overlay::cursor_rects(cursor, view)
            && let Some(shape) = cursor.cursor.shape.as_ref()
            && let Some(pixels) = overlay::cursor_pixels(shape)
        {
            self.layer(&pixels, shape.size, src, dst, true);
        }
        if let Some(text) = &self.overlay {
            let (size, pixels) = overlay::text_pixels(text);
            let width = size.width.min(self.client.width.saturating_sub(8));
            let height = size.height.min(self.client.height.saturating_sub(8));
            if width > 0 && height > 0 {
                self.layer(
                    &pixels,
                    size,
                    Rect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    },
                    Rect {
                        x: 8,
                        y: 8,
                        width,
                        height,
                    },
                    false,
                );
            }
        }
        // PutImage requests are split to respect the server's maximum request size.
        let row = self.client.width as usize * 4;
        let rows = ((self.conn.maximum_request_bytes().saturating_sub(64)) / row).max(1);
        for y in (0..self.client.height as usize).step_by(rows) {
            let h = rows.min(self.client.height as usize - y);
            self.conn
                .put_image(
                    ImageFormat::Z_PIXMAP,
                    self.window,
                    self.gc,
                    self.client.width as u16,
                    h as u16,
                    0,
                    y as i16,
                    0,
                    self.conn
                        .setup()
                        .roots
                        .iter()
                        .find(|s| s.root == self.root)
                        .unwrap()
                        .root_depth,
                    &self.pixels[y * row..(y + h) * row],
                )
                .map_err(|e| native("upload X11 image", e))?;
        }
        self.conn
            .flush()
            .map_err(|e| native("flush X11 image", e))?;
        Ok(Presentation {
            submit_latency: start.elapsed(),
        })
    }

    fn layer(&mut self, pixels: &[u8], size: Size, source: Rect, dest: Rect, alpha: bool) {
        for y in 0..dest.height as usize {
            for x in 0..dest.width as usize {
                let sx = source.x as usize + x * source.width as usize / dest.width as usize;
                let sy = source.y as usize + y * source.height as usize / dest.height as usize;
                let src = (sy * size.width as usize + sx) * 4;
                let dst =
                    ((y + dest.y as usize) * self.client.width as usize + x + dest.x as usize) * 4;
                let a = if alpha {
                    u32::from(pixels[src + 3])
                } else {
                    255
                };
                for c in 0..3 {
                    self.pixels[dst + c] = ((u32::from(pixels[src + c]) * a
                        + u32::from(self.pixels[dst + c]) * (255 - a)
                        + 127)
                        / 255) as u8;
                }
            }
        }
    }

    pub fn present_test_pattern(&mut self, tick: u64) -> Result<Presentation> {
        let start = Instant::now();
        let w = self.client.width as u16;
        let h = self.client.height as u16;
        let fill = |color: u32, rectangles: &[Rectangle]| -> Result<()> {
            self.conn
                .change_gc(self.gc, &ChangeGCAux::new().foreground(color))
                .map_err(|e| native("set pattern color", e))?;
            self.conn
                .poly_fill_rectangle(self.window, self.gc, rectangles)
                .map_err(|e| native("draw X11 pattern", e))?;
            Ok(())
        };
        fill(
            0x102034,
            &[Rectangle {
                x: 0,
                y: 0,
                width: w,
                height: h,
            }],
        )?;
        let y = ((tick * 5) % u64::from(h.max(1))) as u16;
        fill(
            0x287ac9,
            &[Rectangle {
                x: 0,
                y: y as i16,
                width: w,
                height: (h / 6).min(h - y),
            }],
        )?;
        let x = ((tick * 13) % u64::from((w - w / 8).max(1))) as u16;
        fill(
            0xe3c63c,
            &[Rectangle {
                x: x as i16,
                y: (h / 3) as i16,
                width: (w / 8).max(1),
                height: (h / 5).max(1),
            }],
        )?;
        self.conn
            .flush()
            .map_err(|e| native("flush X11 pattern", e))?;
        Ok(Presentation {
            submit_latency: start.elapsed(),
        })
    }
}

impl Drop for NativeRenderer {
    fn drop(&mut self) {
        let _ = self.conn.free_gc(self.gc);
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}
