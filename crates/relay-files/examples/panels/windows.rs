use super::{Model, panel_at};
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

struct PanelDrop {
    target: usize,
    paths: Vec<PathBuf>,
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
            let count = DragQueryFileW(drop, u32::MAX, ptr::null_mut(), 0);
            if DragQueryPoint(drop, &mut point) != 0
                && GetClientRect(hwnd, &mut rect) != 0
                && (1..=32).contains(&count)
                && let Some(target) = panel_at(point.x, rect.right - rect.left)
            {
                let mut paths = Vec::new();
                for index in 0..count {
                    let len = DragQueryFileW(drop, index, ptr::null_mut(), 0);
                    if len == 0 || len > 4096 {
                        paths.clear();
                        break;
                    }
                    let mut buf = vec![0u16; len as usize + 1];
                    let written = DragQueryFileW(drop, index, buf.as_mut_ptr(), buf.len() as u32);
                    if written != len {
                        paths.clear();
                        break;
                    }
                    paths.push(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
                }
                if paths.len() == count as usize {
                    let proxy = &*(data as *const EventLoopProxy<PanelDrop>);
                    let _ = proxy.send_event(PanelDrop { target, paths });
                }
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
            } => *flow = ControlFlow::Exit,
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
    if code != 0 {
        return Err(format!("event loop exited with code {code}").into());
    }
    Ok(())
}
