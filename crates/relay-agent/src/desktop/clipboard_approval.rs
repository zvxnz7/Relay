//! Local confirmation for incoming clipboard file batches.
//! An unavailable dialog always declines the transfer.
use super::Result;

fn description(peer: &str, count: usize, first_file: &str, size: u64) -> String {
    // Authenticated identifiers and filenames are still untrusted display text.
    let display = |value: &str, limit| {
        let mut result = String::new();
        for ch in value.chars().take(limit) {
            if ch.is_control()
                || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{206f}')
            {
                result.extend(ch.escape_default());
            } else {
                result.push(ch);
            }
        }
        result
    };
    let peer = display(peer, 80);
    let first_file = display(first_file, 150);
    format!(
        "Paste {count} copied file(s) from device {peer} into Relay Inbox and the local clipboard?\nFirst file: {first_file} ({size} bytes)"
    )
}

#[cfg(windows)]
fn show_windows_dialog(message: &str) -> std::io::Result<bool> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };
    let wide = |s: &str| {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let message = wide(message);
    let title = wide("Relay clipboard files");
    let result = unsafe {
        MessageBoxW(
            ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(result == IDYES)
    }
}

#[cfg(windows)]
pub(super) async fn confirm(peer: &str, count: usize, file: &str, size: u64) -> Result<bool> {
    confirm_with_thread_setup(peer, count, file, size, || Ok(())).await
}

#[cfg(windows)]
async fn confirm_with_thread_setup(
    peer: &str,
    count: usize,
    file: &str,
    size: u64,
    setup: impl FnOnce() -> std::io::Result<()> + Send + 'static,
) -> Result<bool> {
    use std::sync::{Arc, Mutex};
    use tokio::sync::oneshot;
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW},
    };

    #[derive(Default)]
    struct DialogState {
        thread: u32,
        cancelled: bool,
        finished: bool,
    }
    struct CancelDialog(Arc<Mutex<DialogState>>);
    impl Drop for CancelDialog {
        fn drop(&mut self) {
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
            let mut state = self.0.lock().unwrap();
            state.cancelled = true;
            if !state.finished && state.thread != 0 {
                // The worker has created its message queue. WM_QUIT also ends
                // the modal MessageBox loop if the session stops or times out.
                unsafe {
                    PostThreadMessageW(state.thread, WM_QUIT, 0, 0);
                }
            }
        }
    }

    let message = description(peer, count, file, size);
    let (send, receive) = oneshot::channel();
    let state = Arc::new(Mutex::new(DialogState::default()));
    let _cancel = CancelDialog(state.clone());
    // Do not block the async transport or the application's UI thread.
    std::thread::Builder::new()
        .name("relay-paste-confirmation".into())
        .spawn(move || {
            let result = setup().and_then(|()| {
                // Create the queue before publishing the thread ID for cancellation.
                unsafe {
                    PeekMessageW(&mut MSG::default(), std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                }
                {
                    let mut state = state.lock().unwrap();
                    if state.cancelled {
                        return Ok(false);
                    }
                    state.thread = unsafe { GetCurrentThreadId() };
                }
                show_windows_dialog(&message)
            });
            state.lock().unwrap().finished = true;
            let _ = send.send(result);
        })?;
    Ok(tokio::time::timeout(std::time::Duration::from_secs(120), receive).await???)
}

#[cfg(target_os = "linux")]
pub(super) async fn confirm(peer: &str, count: usize, file: &str, size: u64) -> Result<bool> {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("No graphical desktop is available for paste confirmation".into());
    }
    tokio::time::timeout(
        std::time::Duration::from_secs(120),
        zenity(
            std::ffi::OsStr::new("zenity"),
            &description(peer, count, file, size),
        ),
    )
    .await?
}

#[cfg(target_os = "linux")]
async fn zenity(program: &std::ffi::OsStr, message: &str) -> Result<bool> {
    use std::process::Stdio;
    let status = tokio::process::Command::new(program)
        .args([
            "--question",
            "--no-markup",
            "--default-cancel",
            "--title=Relay clipboard files",
            "--text",
            message,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1 | 5) => Ok(false),
        _ => Err("Paste confirmation dialog failed".into()),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) async fn confirm(_: &str, _: usize, _: &str, _: u64) -> Result<bool> {
    Err("Paste confirmation is unavailable on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_text_cannot_inject_control_characters() {
        let message = description("peer\n\u{1b}<b>żółć</b>", 2, "file\nname", 42);
        assert!(message.contains("file\\nname (42 bytes)"));
        assert_eq!(message.lines().count(), 2);
        assert!(!message.contains('\u{1b}'));
        assert!(message.contains("2 copied file"));
        assert!(message.contains("żółć"));
        assert!(!description("peer", 1, "file\u{202e}txt", 1).contains('\u{202e}'));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "creates an isolated noninteractive Windows window station"]
    fn isolated_native_confirmation() {
        use std::{
            ffi::OsStr,
            os::windows::ffi::OsStrExt,
            ptr,
            time::{Duration, Instant},
        };
        use windows_sys::Win32::{
            Foundation::GENERIC_ALL,
            System::StationsAndDesktops::{
                CreateDesktopW, CreateWindowStationW, GetProcessWindowStation,
                SetProcessWindowStation, SetThreadDesktop,
            },
            UI::WindowsAndMessaging::{FindWindowW, IDNO, IDYES, PostMessageW, WM_COMMAND},
        };
        const CHILD: &str = "RELAY_PRIVATE_PASTE_CONFIRM_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "desktop::clipboard_approval::tests::isolated_native_confirmation",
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
                    let result = child.wait_with_output().unwrap();
                    panic!(
                        "private confirmation test timed out\n{}{}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let result = child.wait_with_output().unwrap();
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let wide = |s: &str| {
            OsStr::new(s)
                .encode_wide()
                .chain(Some(0))
                .collect::<Vec<_>>()
        };
        // Never switch the user's input desktop. Fail before opening a dialog
        // unless this process is in its own noninteractive window station.
        let desktop = unsafe {
            let station = CreateWindowStationW(
                wide(&format!("RelayPasteTest-{}", uuid::Uuid::new_v4())).as_ptr(),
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
            desktop as usize
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for answer in [IDYES, IDNO] {
            let responder = std::thread::spawn(move || {
                let title = wide("Relay clipboard files");
                unsafe {
                    assert_ne!(SetThreadDesktop(desktop as _), 0);
                    let deadline = Instant::now() + Duration::from_secs(5);
                    loop {
                        let window = FindWindowW(ptr::null(), title.as_ptr());
                        if !window.is_null() {
                            assert_ne!(PostMessageW(window, WM_COMMAND, answer as usize, 0), 0);
                            break;
                        }
                        assert!(
                            Instant::now() < deadline,
                            "private confirmation dialog not found"
                        );
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
            });
            let approved = runtime
                .block_on(confirm_with_thread_setup(
                    "test peer",
                    2,
                    "file.txt",
                    42,
                    move || {
                        if unsafe { SetThreadDesktop(desktop as _) } == 0 {
                            Err(std::io::Error::last_os_error())
                        } else {
                            Ok(())
                        }
                    },
                ))
                .unwrap();
            responder.join().unwrap();
            assert_eq!(approved, answer == IDYES);
        }
        // Aborting a session must close a pending confirmation without approval.
        let (seen, waiting) = tokio::sync::oneshot::channel();
        let observer = std::thread::spawn(move || unsafe {
            assert_ne!(SetThreadDesktop(desktop as _), 0);
            let title = wide("Relay clipboard files");
            let deadline = Instant::now() + Duration::from_secs(5);
            while FindWindowW(ptr::null(), title.as_ptr()).is_null() {
                assert!(
                    Instant::now() < deadline,
                    "private confirmation dialog not found"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            seen.send(()).unwrap();
            while !FindWindowW(ptr::null(), title.as_ptr()).is_null() {
                assert!(
                    Instant::now() < deadline,
                    "private confirmation dialog did not close"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        runtime.block_on(async {
            let dialog = tokio::spawn(async move {
                confirm_with_thread_setup("test peer", 2, "file.txt", 42, move || {
                    if unsafe { SetThreadDesktop(desktop as _) } == 0 {
                        Err(std::io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                })
                .await
            });
            waiting.await.unwrap();
            dialog.abort();
            assert!(dialog.await.unwrap_err().is_cancelled());
        });
        observer.join().unwrap();
        // The child owns all private handles. Process exit releases them.
        std::process::exit(0);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn dialog_exit_status_fails_closed() {
        use std::{ffi::OsStr, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("dialog");
        for (code, expected) in [
            (0, Some(true)),
            (1, Some(false)),
            (5, Some(false)),
            (2, None),
        ] {
            std::fs::write(&script, format!("#!/bin/sh\nexit {code}\n")).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
            let result = zenity(script.as_os_str(), "test").await;
            assert_eq!(result.ok(), expected);
        }
        assert!(
            zenity(OsStr::new("/nonexistent/relay-zenity"), "test")
                .await
                .is_err()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "requires the private Xvfb session created by the test script"]
    async fn isolated_x11_confirmation() {
        assert_eq!(
            std::env::var("RELAY_PRIVATE_PASTE_TEST").as_deref(),
            Ok("1")
        );
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("XAUTHORITY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
        let expected = std::env::var("RELAY_PRIVATE_PASTE_EXPECT").unwrap() == "yes";
        assert_eq!(
            confirm("test peer", 2, "file.txt", 42).await.unwrap(),
            expected
        );
    }
}
