use super::{Model, ole::OleTarget, panel_at};
use std::{error::Error, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr, rc::Rc};
use tao::{
    event::{ElementState, Event, MouseButton, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::{
        run_return::EventLoopExtRunReturn,
        windows::{WindowBuilderExtWindows, WindowExtWindows},
    },
    window::WindowBuilder,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        GetDC, Rectangle, ReleaseDC, ScreenToClient, SetBkMode, TRANSPARENT, TextOutW,
    },
    UI::{
        Shell::{
            DefSubclassProc, DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint,
            RemoveWindowSubclass, SetWindowSubclass,
        },
        WindowsAndMessaging::{
            GetClientRect, GetCursorPos, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONQUESTION,
            MB_OK, MB_YESNO, MessageBoxW, WM_DROPFILES, WM_NCDESTROY,
        },
    },
};

pub(super) struct PanelDrop {
    pub(super) target: usize,
    pub(super) paths: Vec<PathBuf>,
}

// The caller owns a valid HDROP until it calls DragFinish.
pub(super) unsafe fn drop_paths(drop: *mut std::ffi::c_void) -> Option<Vec<PathBuf>> {
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, ptr::null_mut(), 0);
        if !(1..=32).contains(&count) {
            return None;
        }
        let mut paths = Vec::with_capacity(count as usize);
        for index in 0..count {
            let len = DragQueryFileW(drop, index, ptr::null_mut(), 0);
            if len == 0 || len > 4096 {
                return None;
            }
            let mut buf = vec![0u16; len as usize + 1];
            if DragQueryFileW(drop, index, buf.as_mut_ptr(), buf.len() as u32) != len {
                return None;
            }
            paths.push(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
        }
        Some(paths)
    }
}

// The proxy is boxed for the entire lifetime of this window subclass. Windows
// calls this procedure on the window thread, and WM_NCDESTROY removes it.
unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_DROPFILES {
        // The shell owns the HDROP until DragFinish. Bound both count and paths.
        unsafe {
            let drop = w as *mut std::ffi::c_void;
            let mut point = POINT::default();
            let mut rect = RECT::default();
            if DragQueryPoint(drop, &mut point) != 0
                && GetClientRect(hwnd, &mut rect) != 0
                && let Some(target) = panel_at(point.x, rect.right - rect.left)
                && let Some(paths) = drop_paths(drop)
            {
                let proxy = &*(data as *const EventLoopProxy<PanelDrop>);
                let _ = proxy.send_event(PanelDrop { target, paths });
            }
            DragFinish(drop);
        }
        return 0;
    }
    unsafe {
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(subclass), id);
        }
        DefSubclassProc(hwnd, message, w, l)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn message(hwnd: HWND, text: &str, question: bool) -> bool {
    let text = wide(text);
    let title = wide("Relay native panels");
    let flags = if question {
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2
    } else {
        MB_OK | MB_ICONERROR
    };
    // The UTF-16 buffers remain alive throughout the synchronous dialog.
    unsafe { MessageBoxW(hwnd, text.as_ptr(), title.as_ptr(), flags) == IDYES }
}

fn cursor_panel(hwnd: HWND) -> Option<usize> {
    let mut point = POINT::default();
    let mut rect = RECT::default();
    // Read the cursor only in response to a user-initiated drag gesture.
    unsafe {
        if GetCursorPos(&mut point) == 0
            || ScreenToClient(hwnd, &mut point) == 0
            || GetClientRect(hwnd, &mut rect) == 0
        {
            return None;
        }
    }
    panel_at(point.x, rect.right - rect.left)
}

fn paint(hwnd: HWND, model: &Model) {
    let mut rect = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        SetBkMode(dc, TRANSPARENT as i32);
        let text = wide("Drag a sample into another panel. Copies require confirmation.");
        TextOutW(dc, 12, 12, text.as_ptr(), (text.len() - 1) as i32);
        for (index, panel) in model.panels.iter().enumerate() {
            let left = rect.right * index as i32 / 3 + 4;
            let right = rect.right * (index as i32 + 1) / 3 - 4;
            Rectangle(dc, left, 42, right, rect.bottom - 8);
            let label = wide(panel.device);
            TextOutW(dc, left + 12, 56, label.as_ptr(), (label.len() - 1) as i32);
            let label = wide("Drag sample file");
            TextOutW(dc, left + 12, 86, label.as_ptr(), (label.len() - 1) as i32);
        }
        ReleaseDC(hwnd, dc);
    }
}

pub fn run(model: Rc<Model>) -> Result<(), Box<dyn Error>> {
    let mut event_loop = EventLoopBuilder::<PanelDrop>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Relay native panels")
        .with_inner_size(tao::dpi::LogicalSize::new(780.0, 220.0))
        .with_drag_and_drop(false)
        .build(&event_loop)?;
    let hwnd = window.hwnd() as HWND;
    // The shell's WM_DROPFILES path and OLE's IDropTarget are distinct.
    let ole_target = OleTarget::register(hwnd, event_loop.create_proxy())?;
    let proxy = Box::new(event_loop.create_proxy());
    // Keep the proxy alive until the subclass is removed.
    let installed = unsafe {
        SetWindowSubclass(
            hwnd,
            Some(subclass),
            1,
            (&*proxy as *const EventLoopProxy<PanelDrop>) as usize,
        )
    };
    if installed == 0 {
        return Err("could not register native drop target".into());
    }
    unsafe {
        DragAcceptFiles(hwnd, 1);
    }
    window.request_redraw();
    let code = event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::RedrawRequested(_) => paint(hwnd, &model),
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => window.request_redraw(),
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *flow = ControlFlow::Exit;
                // Wake the OLE message loop before releasing the drop target.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                }
            }
            Event::WindowEvent {
                event:
                    WindowEvent::MouseInput {
                        state: ElementState::Pressed,
                        button: MouseButton::Left,
                        ..
                    },
                ..
            } => {
                if let Some(index) = cursor_panel(hwnd) {
                    let result = drag::start_drag(
                        &window,
                        drag::DragItem::Files(vec![model.panels[index].sample.clone()]),
                        drag::Image::Raw(include_bytes!("../drag-icon.png").to_vec()),
                        |result, _| eprintln!("Native drag ended with {result:?}"),
                        Default::default(),
                    );
                    if let Err(error) = result {
                        message(hwnd, &error.to_string(), false);
                    }
                }
            }
            Event::UserEvent(drop) => match model.resolve(&drop.paths, drop.target) {
                Ok(selection) if message(hwnd, &model.prompt(&selection), true) => {
                    match model.copy(selection) {
                        Ok(()) => eprintln!("Panel copy completed"),
                        Err(error) => {
                            message(hwnd, &error.to_string(), false);
                        }
                    }
                }
                Err(error) => {
                    message(hwnd, &error.to_string(), false);
                }
                _ => (),
            },
            _ => (),
        }
    });
    unsafe {
        DragAcceptFiles(hwnd, 0);
        RemoveWindowSubclass(hwnd, Some(subclass), 1);
    }
    drop(proxy);
    drop(ole_target);
    if code != 0 {
        return Err(format!("event loop exited with code {code}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;
    use windows_sys::Win32::{
        System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        UI::Shell::DROPFILES,
    };

    // Build the same movable Unicode HDROP layout used by the shell.
    fn make_drop(paths: &[&str], point: POINT) -> *mut std::ffi::c_void {
        let mut names: Vec<u16> = paths
            .iter()
            .flat_map(|path| path.encode_utf16().chain(Some(0)))
            .collect();
        names.push(0);
        if paths.is_empty() {
            names.push(0);
        }
        let header = size_of::<DROPFILES>();
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, header + names.len() * size_of::<u16>());
            assert!(!handle.is_null());
            let memory = GlobalLock(handle).cast::<u8>();
            assert!(!memory.is_null());
            memory.cast::<DROPFILES>().write(DROPFILES {
                pFiles: header as u32,
                pt: point,
                fNC: 0,
                fWide: 1,
            });
            ptr::copy_nonoverlapping(names.as_ptr(), memory.add(header).cast(), names.len());
            GlobalUnlock(handle);
            handle.cast()
        }
    }

    fn query(paths: &[&str]) -> Option<Vec<PathBuf>> {
        let drop = make_drop(paths, POINT::default());
        unsafe {
            let result = drop_paths(drop);
            DragFinish(drop);
            result
        }
    }

    #[test]
    fn shell_drop_preserves_unicode_and_limits_file_count() {
        let names = [r"C:\Relay\żółć.txt", r"C:\Relay\日本語.txt"];
        assert_eq!(query(&names).unwrap(), names.map(PathBuf::from).to_vec());
        assert!(query(&[]).is_none());
        assert!(query(&["file"; 33]).is_none());
    }

    #[test]
    #[ignore = "creates an isolated noninteractive Windows window station"]
    fn isolated_native_drop_target() {
        const CHILD: &str = "RELAY_PRIVATE_DROP_TARGET_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "panels::windows::tests::isolated_native_drop_target",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while child.try_wait().unwrap().is_none() {
                if std::time::Instant::now() >= deadline {
                    child.kill().unwrap();
                    let result = child.wait_with_output().unwrap();
                    panic!(
                        "private drop-target test timed out: {}{}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "private drop-target test failed: {}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }

        use tao::platform::windows::EventLoopBuilderExtWindows;
        use windows_sys::Win32::{
            Foundation::GENERIC_ALL,
            System::StationsAndDesktops::{
                CreateDesktopW, CreateWindowStationW, GetProcessWindowStation,
                SetProcessWindowStation, SetThreadDesktop,
            },
            UI::WindowsAndMessaging::SendMessageW,
        };
        // Establish isolation before creating any window. Never switch desktops.
        let mut rect = RECT::default();
        unsafe {
            let name = wide(&format!("RelayDropTest-{}", uuid::Uuid::new_v4()));
            let station = CreateWindowStationW(name.as_ptr(), 0, GENERIC_ALL, ptr::null());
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
        let mut event_loop = builder.build();
        let window = WindowBuilder::new()
            .with_visible(false)
            .with_drag_and_drop(false)
            .with_inner_size(tao::dpi::LogicalSize::new(780.0, 220.0))
            .build(&event_loop)
            .unwrap();
        let hwnd = window.hwnd() as HWND;
        let proxy = Box::new(event_loop.create_proxy());
        unsafe {
            assert_ne!(
                SetWindowSubclass(
                    hwnd,
                    Some(subclass),
                    1,
                    (&*proxy as *const EventLoopProxy<PanelDrop>) as usize
                ),
                0
            );
            assert_ne!(GetClientRect(hwnd, &mut rect), 0);
            let drop = make_drop(
                &[r"C:\Relay\żółć.txt"],
                POINT {
                    x: rect.right * 5 / 6,
                    y: 10,
                },
            );
            // The subclass consumes and releases the synthetic HDROP.
            SendMessageW(hwnd, WM_DROPFILES, drop as usize, 0);
        }
        event_loop.run_return(|event, _, flow| {
            *flow = ControlFlow::Wait;
            if let Event::UserEvent(drop) = event {
                // This is a dedicated subprocess. Exit after checking the
                // event so the private window station is destroyed by Windows.
                if drop.target != 2 || drop.paths != [PathBuf::from(r"C:\Relay\żółć.txt")] {
                    eprintln!("unexpected native drop target or paths");
                    std::process::exit(1);
                }
                std::process::exit(0);
            }
        });
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass), 1);
        }
        panic!("private event loop ended before receiving the drop");
    }
}
