//! OLE drop target for the Windows panel host. All callbacks run on its UI thread.
use super::{
    panel_at,
    windows::{PanelDrop, drop_paths},
};
use ::windows::{
    Win32::{
        Foundation::{HWND, POINTL},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget,
                IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
                ReleaseStgMedium, RevokeDragDrop,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
    },
    core::{Ref, implement},
};
use std::{cell::Cell, error::Error, ptr};
use tao::event_loop::EventLoopProxy;
use windows_sys::Win32::{
    Foundation::{HWND as RawHwnd, POINT, RECT},
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::GetClientRect,
};

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

#[implement(IDropTarget)]
struct PanelTarget {
    hwnd: isize,
    proxy: EventLoopProxy<PanelDrop>,
    accepts: Cell<bool>,
}

impl PanelTarget {
    fn panel(&self, point: &POINTL) -> Option<usize> {
        let hwnd = self.hwnd as RawHwnd;
        let mut client = POINT {
            x: point.x,
            y: point.y,
        };
        let mut rect = RECT::default();
        // OLE supplies screen coordinates at the time of the drop.
        unsafe {
            if ScreenToClient(hwnd, &mut client) == 0
                || GetClientRect(hwnd, &mut rect) == 0
                || client.y < 0
                || client.y >= rect.bottom
            {
                return None;
            }
        }
        panel_at(client.x, rect.right - rect.left)
    }

    fn effect(&self, point: &POINTL, effect: *mut DROPEFFECT) {
        if effect.is_null() {
            return;
        }
        unsafe {
            let copy_allowed = (*effect).0 & DROPEFFECT_COPY.0 != 0;
            *effect = if self.accepts.get() && copy_allowed && self.panel(point).is_some() {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for PanelTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        // Query the format without retrieving any paths during hover.
        self.accepts.set(
            data.as_ref()
                .is_some_and(|object| unsafe { object.QueryGetData(&file_format()).is_ok() }),
        );
        self.effect(point, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        self.effect(point, effect);
        Ok(())
    }

    fn DragLeave(&self) -> ::windows::core::Result<()> {
        self.accepts.set(false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        self.effect(point, effect);
        let accepted = !effect.is_null() && unsafe { *effect == DROPEFFECT_COPY };
        self.accepts.set(false);
        if !accepted {
            return Ok(());
        }
        let target = self.panel(point);
        let paths = data.as_ref().and_then(|object| unsafe {
            let mut medium = object.GetData(&file_format()).ok()?;
            let paths = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                drop_paths(medium.u.hGlobal.0)
            } else {
                None
            };
            // The data object owns the storage according to STGMEDIUM rules.
            ReleaseStgMedium(&mut medium);
            paths
        });
        let sent = match (target, paths) {
            (Some(target), Some(paths)) => {
                self.proxy.send_event(PanelDrop { target, paths }).is_ok()
            }
            _ => false,
        };
        if !sent {
            unsafe {
                *effect = DROPEFFECT_NONE;
            }
        }
        Ok(())
    }
}

/// Owns the registration and the matching OLE apartment initialization.
pub(super) struct OleTarget {
    hwnd: HWND,
    target: Option<IDropTarget>,
}
impl OleTarget {
    pub(super) fn register(
        hwnd: RawHwnd,
        proxy: EventLoopProxy<PanelDrop>,
    ) -> Result<Self, Box<dyn Error>> {
        let hwnd = HWND(hwnd);
        unsafe {
            OleInitialize(None)?;
        }
        let target: IDropTarget = PanelTarget {
            hwnd: hwnd.0 as isize,
            proxy,
            accepts: Cell::new(false),
        }
        .into();
        if let Err(error) = unsafe { RegisterDragDrop(hwnd, &target) } {
            drop(target);
            unsafe {
                OleUninitialize();
            }
            return Err(error.into());
        }
        Ok(Self {
            hwnd,
            target: Some(target),
        })
    }
}
impl Drop for OleTarget {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = RevokeDragDrop(self.hwnd) {
                eprintln!("Could not revoke OLE drop target: {error}");
            }
            // Release the interface before balancing OleInitialize.
            drop(self.target.take());
            OleUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "creates an isolated noninteractive Windows window station"]
    fn isolated_ole_drop_target() {
        use ::windows::{
            Win32::{
                Foundation::POINTL,
                System::{
                    Com::{IBindCtx, IDataObject},
                    Ole::DROPEFFECT_MOVE,
                },
                UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
            },
            core::PCWSTR,
        };
        use std::{
            ffi::OsStr,
            os::windows::ffi::OsStrExt,
            time::{Duration, Instant},
        };
        use tao::platform::windows::WindowExtWindows;
        use tao::{
            event::Event,
            event_loop::{ControlFlow, EventLoopBuilder},
            platform::{
                run_return::EventLoopExtRunReturn,
                windows::{EventLoopBuilderExtWindows, WindowBuilderExtWindows},
            },
            window::WindowBuilder,
        };
        use windows_sys::Win32::{
            Foundation::GENERIC_ALL,
            Graphics::Gdi::ClientToScreen,
            System::StationsAndDesktops::{
                CreateDesktopW, CreateWindowStationW, GetProcessWindowStation,
                SetProcessWindowStation, SetThreadDesktop,
            },
        };

        const CHILD: &str = "RELAY_PRIVATE_OLE_TARGET_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "panels::ole::tests::isolated_ole_drop_target",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(30);
            while child.try_wait().unwrap().is_none() {
                if Instant::now() >= deadline {
                    child.kill().unwrap();
                    let output = child.wait_with_output().unwrap();
                    panic!(
                        "private OLE test timed out: {}{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "private OLE test failed: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let wide = |s: &str| {
            OsStr::new(s)
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        // Never switch the user's input desktop. All windows belong to this subprocess.
        unsafe {
            let station = CreateWindowStationW(
                wide(&format!("RelayOleTest-{}", uuid::Uuid::new_v4())).as_ptr(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!station.is_null(), "{}", std::io::Error::last_os_error());
            assert_ne!(SetProcessWindowStation(station), 0);
            assert_eq!(GetProcessWindowStation(), station);
            let desktop = CreateDesktopW(
                wide("Default").as_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                GENERIC_ALL,
                ptr::null(),
            );
            assert!(!desktop.is_null(), "{}", std::io::Error::last_os_error());
            assert_ne!(SetThreadDesktop(desktop), 0);
        }
        let mut builder = EventLoopBuilder::<PanelDrop>::with_user_event();
        builder.with_any_thread(true);
        let mut events = builder.build();
        let window = WindowBuilder::new()
            .with_visible(false)
            .with_drag_and_drop(false)
            .with_inner_size(tao::dpi::LogicalSize::new(780.0, 220.0))
            .build(&events)
            .unwrap();
        let hwnd = window.hwnd() as RawHwnd;
        let target = OleTarget::register(hwnd, events.create_proxy()).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("żółć.txt");
        std::fs::write(&path, b"synthetic OLE drop").unwrap();
        let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let item: IShellItem =
            unsafe { SHCreateItemFromParsingName(PCWSTR(path_wide.as_ptr()), None::<&IBindCtx>) }
                .unwrap();
        let object: IDataObject =
            unsafe { item.BindToHandler(None::<&IBindCtx>, &BHID_DataObject) }.unwrap();
        let mut rect = RECT::default();
        assert_ne!(unsafe { GetClientRect(hwnd, &mut rect) }, 0);
        let mut point = POINT {
            x: rect.right * 5 / 6,
            y: rect.bottom / 2,
        };
        assert_ne!(unsafe { ClientToScreen(hwnd, &mut point) }, 0);
        let point = POINTL {
            x: point.x,
            y: point.y,
        };
        let interface = target.target.as_ref().unwrap();
        let mut effect = DROPEFFECT_MOVE;
        unsafe { interface.DragEnter(&object, MODIFIERKEYS_FLAGS(0), point, &mut effect) }.unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        unsafe { interface.DragLeave() }.unwrap();
        effect = DROPEFFECT_COPY;
        unsafe { interface.DragEnter(&object, MODIFIERKEYS_FLAGS(0), point, &mut effect) }.unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        effect = DROPEFFECT_COPY;
        unsafe {
            interface.DragOver(
                MODIFIERKEYS_FLAGS(0),
                POINTL {
                    x: -10000,
                    y: -10000,
                },
                &mut effect,
            )
        }
        .unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        let mut received = None;
        let mut dispatched = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        events.run_return(|event, _, flow| {
            *flow = ControlFlow::WaitUntil(deadline);
            match event {
                Event::NewEvents(_) if !dispatched => {
                    dispatched = true;
                    let mut effect = DROPEFFECT_COPY;
                    unsafe { interface.Drop(&object, MODIFIERKEYS_FLAGS(0), point, &mut effect) }
                        .unwrap();
                    assert_eq!(effect, DROPEFFECT_COPY);
                }
                Event::UserEvent(drop) => {
                    received = Some(drop);
                    *flow = ControlFlow::Exit;
                    // This private test window is never shown. Wake the message
                    // loop explicitly so its GetMessage call can also terminate.
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                    }
                }
                Event::NewEvents(_) if Instant::now() >= deadline => *flow = ControlFlow::Exit,
                _ => (),
            }
        });
        let received = received.expect("OLE target did not deliver the drop");
        assert_eq!(received.target, 2);
        assert_eq!(received.paths.len(), 1);
        assert_eq!(
            received.paths[0].canonicalize().unwrap(),
            path.canonicalize().unwrap()
        );
        drop(object);
        drop(item);
        drop(target);
    }
}
