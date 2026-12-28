//! C ABI used by the Android JNI and iOS Swift bridges.
//! Returned strings and buffers must be released with the matching free function.
use crate::{
    controller::{Controller, Route},
    files::LibraryRequest,
    session::{Options, Session},
    terminal::Terminal,
    wire::{Button, InputKind, NormalizedPoint, Result, State},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use relay_clipboard::{Representation, Snapshot};
use relay_protocol::management;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

struct Mobile {
    controller: Arc<Controller>,
    directory: PathBuf,
    session: Mutex<Option<Session>>,
    terminal: Mutex<Option<Terminal>>,
    commands: Mutex<()>,
}
struct Globals {
    runtime: tokio::runtime::Runtime,
    handles: Mutex<HashMap<u64, Arc<Mobile>>>,
    next: AtomicU64,
}
fn globals() -> &'static Globals {
    static GLOBAL: OnceLock<Globals> = OnceLock::new();
    GLOBAL.get_or_init(|| Globals {
        runtime: tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Cannot start Relay runtime"),
        handles: Mutex::new(HashMap::new()),
        next: AtomicU64::new(1),
    })
}
fn mobile(handle: u64) -> Result<Arc<Mobile>> {
    globals()
        .handles
        .lock()
        .map_err(|_| "Handle registry unavailable")?
        .get(&handle)
        .cloned()
        .ok_or("Invalid controller handle".into())
}
fn text(ptr: *const c_char) -> Result<String> {
    if ptr.is_null() {
        return Err("Missing argument".into());
    }
    // The native bridge provides a valid, NUL-terminated string for the duration of this call.
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    if bytes.len() > 8 * 1024 * 1024 {
        return Err("Argument too large".into());
    }
    Ok(std::str::from_utf8(bytes)?.to_owned())
}
fn response(f: impl FnOnce() -> Result<Value> + std::panic::UnwindSafe) -> *mut c_char {
    let value = match std::panic::catch_unwind(f) {
        Ok(Ok(value)) => json!({"ok":value}),
        Ok(Err(error)) => json!({"error":error.to_string()}),
        Err(_) => json!({"error":"Internal Relay error"}),
    };
    CString::new(value.to_string())
        .expect("JSON escapes NUL")
        .into_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_generate_identity() -> *mut c_char {
    response(|| {
        let id = relay_identity::DeviceIdentity::generate()?;
        Ok(json!({"keyPem":id.key_pem(),"certPem":id.cert_pem()}))
    })
}

/// Open using identity material loaded from the platform's secure storage.
#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_open(
    key: *const c_char,
    cert: *const c_char,
    directory: *const c_char,
) -> *mut c_char {
    response(|| {
        let (key, cert, directory) = (text(key)?, text(cert)?, PathBuf::from(text(directory)?));
        if !directory.is_absolute() {
            return Err("A private absolute data directory is required".into());
        }
        let controller = globals()
            .runtime
            .block_on(async { Controller::new(&key, &cert, directory.clone()) })?;
        let handle = globals().next.fetch_add(1, Ordering::Relaxed);
        globals()
            .handles
            .lock()
            .map_err(|_| "Handle registry unavailable")?
            .insert(
                handle,
                Arc::new(Mobile {
                    controller: Arc::new(controller),
                    directory,
                    session: Mutex::new(None),
                    terminal: Mutex::new(None),
                    commands: Mutex::new(()),
                }),
            );
        Ok(json!({"handle":handle}))
    })
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Identity,
    Devices,
    Forget {
        id: String,
    },
    PairInvitation {
        invitation: String,
        route: Route,
    },
    PairStart {
        route: Route,
    },
    PairConfirm,
    PairCancel,
    Manage {
        id: String,
        route: Option<Route>,
        request: management::Request,
    },
    Connect {
        id: String,
        route: Option<Route>,
        options: Options,
    },
    Disconnect,
    TerminalStart {
        id: String,
        route: Option<Route>,
        shell: management::TerminalShell,
        rows: u16,
        cols: u16,
    },
    TerminalInput {
        data: String,
    },
    TerminalResize {
        rows: u16,
        cols: u16,
    },
    TerminalPoll,
    TerminalStop,
    Status,
    Poll,
    Input {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
        input: Input,
    },
    ReleaseInput {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
    },
    ClipboardText {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
        text: String,
    },
    ClipboardImage {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
        width: u32,
        height: u32,
        rgba: String,
    },
    ValidateFileName {
        name: String,
    },
    Upload {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
        name: String,
    },
    Library {
        #[serde(rename = "sessionId")]
        session_id: uuid::Uuid,
        request: LibraryRequest,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Input {
    Absolute { x: u16, y: u16 },
    Relative { dx: i32, dy: i32 },
    Scroll { vertical: i32, horizontal: i32 },
    Button { button: String, down: bool },
    Key { usage: u16, down: bool },
}
impl Input {
    fn convert(self) -> Result<InputKind> {
        fn state(down: bool) -> State {
            if down { State::Down } else { State::Up }
        }
        Ok(match self {
            Self::Absolute { x, y } => InputKind::Absolute(NormalizedPoint { x, y }),
            Self::Relative { dx, dy } => InputKind::Relative { dx, dy },
            Self::Scroll {
                vertical,
                horizontal,
            } => InputKind::Scroll {
                vertical,
                horizontal,
            },
            Self::Key { usage, down } => InputKind::Key {
                key: usage,
                state: state(down),
            },
            Self::Button { button, down } => InputKind::Button {
                button: match button.as_str() {
                    "left" => Button::Left,
                    "right" => Button::Right,
                    "middle" => Button::Middle,
                    "back" => Button::Back,
                    "forward" => Button::Forward,
                    _ => return Err("Invalid mouse button".into()),
                },
                state: state(down),
            },
        })
    }
}
fn with_session<T>(m: &Mobile, id: uuid::Uuid, f: impl FnOnce(&Session) -> Result<T>) -> Result<T> {
    let guard = m.session.lock().map_err(|_| "Session unavailable")?;
    let session = guard.as_ref().ok_or("No active session")?;
    session.check_id(id)?;
    f(session)
}
fn dispatch(m: &Mobile, command: Command) -> Result<Value> {
    let _serial = if matches!(
        &command,
        Command::Input { .. }
            | Command::ReleaseInput { .. }
            | Command::Status
            | Command::Poll
            | Command::TerminalInput { .. }
            | Command::TerminalResize { .. }
            | Command::TerminalPoll
            | Command::ClipboardText { .. }
            | Command::ClipboardImage { .. }
            | Command::ValidateFileName { .. }
            | Command::Upload { .. }
            | Command::Library { .. }
    ) {
        None
    } else {
        Some(m.commands.lock().map_err(|_| "Command queue unavailable")?)
    };
    let runtime = &globals().runtime;
    match command {
        Command::Identity => Ok(json!({"id":m.controller.identity.device_id()})),
        Command::Devices => {
            m.controller.trust.refresh()?;
            let devices: Vec<_> = m.controller.trust.list().into_iter().map(|d| json!({
                "id":d.device_id,"name":d.name,"os":d.os,"address":d.endpoint_hint,"pairedAtMs":d.paired_at_ms
            })).collect();
            Ok(json!(devices))
        }
        Command::Forget { id } => {
            m.terminal
                .lock()
                .map_err(|_| "Terminal unavailable")?
                .take();
            if let Some(session) = m.session.lock().map_err(|_| "Session unavailable")?.take() {
                session.stop();
            }
            Ok(json!(m.controller.trust.remove(&id)?))
        }
        Command::PairInvitation { invitation, route } => Ok(json!(
            runtime.block_on(m.controller.pair_invitation(&invitation, route))?
        )),
        Command::PairStart { route } => {
            let (id, code) = runtime.block_on(m.controller.pair_start(route))?;
            Ok(json!({"id":id,"code":code}))
        }
        Command::PairConfirm => Ok(json!(runtime.block_on(m.controller.pair_confirm())?)),
        Command::PairCancel => {
            m.controller.pair_cancel()?;
            Ok(Value::Null)
        }
        Command::Manage { id, route, request } => Ok(serde_json::to_value(
            runtime.block_on(m.controller.manage(&id, route, request))?,
        )?),
        Command::Connect { id, route, options } => {
            if let Some(old) = m.session.lock().map_err(|_| "Session unavailable")?.take() {
                old.stop();
            }
            let session = runtime.block_on(Session::start(
                m.controller.clone(),
                id,
                route,
                options,
                m.directory.clone(),
            ))?;
            let id = session.id();
            *m.session.lock().map_err(|_| "Session unavailable")? = Some(session);
            Ok(json!({ "sessionId": id }))
        }
        Command::TerminalStart {
            id,
            route,
            shell,
            rows,
            cols,
        } => {
            m.terminal
                .lock()
                .map_err(|_| "Terminal unavailable")?
                .take();
            let terminal = runtime.block_on(Terminal::start(
                m.controller.clone(),
                id,
                route,
                shell,
                rows,
                cols,
            ))?;
            *m.terminal.lock().map_err(|_| "Terminal unavailable")? = Some(terminal);
            Ok(Value::Null)
        }
        Command::TerminalInput { data } => {
            m.terminal
                .lock()
                .map_err(|_| "Terminal unavailable")?
                .as_ref()
                .ok_or("No terminal")?
                .input(data)?;
            Ok(Value::Null)
        }
        Command::TerminalResize { rows, cols } => {
            m.terminal
                .lock()
                .map_err(|_| "Terminal unavailable")?
                .as_ref()
                .ok_or("No terminal")?
                .resize(rows, cols)?;
            Ok(Value::Null)
        }
        Command::TerminalPoll => Ok(m
            .terminal
            .lock()
            .map_err(|_| "Terminal unavailable")?
            .as_ref()
            .and_then(Terminal::poll)
            .unwrap_or(Value::Null)),
        Command::TerminalStop => {
            m.terminal
                .lock()
                .map_err(|_| "Terminal unavailable")?
                .take();
            Ok(Value::Null)
        }
        Command::Disconnect => {
            if let Some(session) = m.session.lock().map_err(|_| "Session unavailable")?.take() {
                session.stop();
            }
            Ok(Value::Null)
        }
        Command::Status => Ok(m
            .session
            .lock()
            .map_err(|_| "Session unavailable")?
            .as_ref()
            .map(Session::status)
            .unwrap_or_else(|| json!({"connected":false,"detail":"Disconnected"}))),
        Command::Poll => Ok(m
            .session
            .lock()
            .map_err(|_| "Session unavailable")?
            .as_ref()
            .and_then(Session::next_event)
            .unwrap_or(Value::Null)),
        Command::ReleaseInput { session_id } => {
            with_session(m, session_id, Session::release_input)?;
            Ok(Value::Null)
        }
        Command::Input { session_id, input } => {
            with_session(m, session_id, |s| s.input(input.convert()?))?;
            Ok(Value::Null)
        }
        Command::ClipboardText { session_id, text } => {
            if text.len() > 4 * 1024 * 1024 {
                return Err("Clipboard is too large".into());
            }
            with_session(m, session_id, |s| {
                s.clipboard(Snapshot {
                    representations: vec![Representation::Text(text)],
                })
            })?;
            Ok(Value::Null)
        }
        Command::ClipboardImage {
            session_id,
            width,
            height,
            rgba,
        } => {
            let bytes = STANDARD.decode(rgba)?;
            if bytes.len() > 4 * 1024 * 1024
                || u64::from(width)
                    .checked_mul(u64::from(height))
                    .and_then(|n| n.checked_mul(4))
                    != Some(bytes.len() as u64)
                || width == 0
                || height == 0
            {
                return Err("Invalid clipboard image".into());
            }
            with_session(m, session_id, |s| {
                s.clipboard(Snapshot {
                    representations: vec![Representation::Image {
                        width,
                        height,
                        rgba: bytes,
                    }],
                })
            })?;
            Ok(Value::Null)
        }
        Command::ValidateFileName { name } => {
            crate::files::staged_name(&name)?;
            Ok(Value::Null)
        }
        Command::Upload { session_id, name } => {
            with_session(m, session_id, |s| s.upload(name))?;
            Ok(Value::Null)
        }
        Command::Library {
            session_id,
            request,
        } => {
            with_session(m, session_id, |s| s.library(request))?;
            Ok(Value::Null)
        }
    }
}

/// Run a JSON command. This can block for network operations and must run off the UI thread.
#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_call(handle: u64, command: *const c_char) -> *mut c_char {
    response(|| {
        let command = text(command)?;
        let parsed = serde_json::from_str(&command)?;
        let m = mobile(handle)?;
        dispatch(&m, parsed)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_close(handle: u64) {
    let _ = std::panic::catch_unwind(|| {
        if let Ok(mut handles) = globals().handles.lock() {
            handles.remove(&handle);
        }
    });
}

/// Take one frame (kind 1) or one 20 ms stereo 48 kHz signed little-endian PCM block (kind 2).
/// The caller owns the returned buffer and must pass its exact length to relay_mobile_free_bytes.
#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_take(
    handle: u64,
    session_id: *const c_char,
    kind: u32,
    length: *mut usize,
) -> *mut u8 {
    if length.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        *length = 0;
    }
    let bytes = std::panic::catch_unwind(|| {
        let m = mobile(handle).ok()?;
        let guard = m.session.lock().ok()?;
        let session = guard.as_ref()?;
        let id = uuid::Uuid::parse_str(&text(session_id).ok()?).ok()?;
        session.check_id(id).ok()?;
        match kind {
            1 => session.frame(),
            2 => session.audio(),
            _ => None,
        }
    })
    .ok()
    .flatten();
    let Some(bytes) = bytes else {
        return std::ptr::null_mut();
    };
    let mut boxed = bytes.into_boxed_slice();
    unsafe {
        *length = boxed.len();
    }
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    ptr
}

#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        unsafe {
            drop(CString::from_raw(ptr));
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn relay_mobile_free_bytes(ptr: *mut u8, length: usize) {
    if !ptr.is_null() && length > 0 {
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                ptr, length,
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_commands_require_an_explicit_id() {
        let id = uuid::Uuid::new_v4().to_string();
        let commands = [
            json!({"kind":"releaseInput"}),
            json!({"kind":"input","input":{"type":"key","usage":4,"down":true}}),
            json!({"kind":"clipboardText","text":"hello"}),
            json!({"kind":"clipboardImage","width":1,"height":1,"rgba":"AAAAAA=="}),
            json!({"kind":"upload","name":"file.txt"}),
            json!({"kind":"library","request":{"kind":"list"}}),
        ];
        for mut command in commands {
            assert!(serde_json::from_value::<Command>(command.clone()).is_err());
            command["sessionId"] = json!(id);
            assert!(serde_json::from_value::<Command>(command).is_ok());
        }
    }
}
