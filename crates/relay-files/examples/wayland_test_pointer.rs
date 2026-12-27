//! Virtual pointer for the private headless drag test. Never targets a shared desktop.
#[cfg(target_os = "linux")]
mod linux {
    use std::{
        error::Error,
        io::{self, BufRead, Write},
        os::unix::fs::{FileTypeExt, PermissionsExt},
        path::PathBuf,
        time::Instant,
    };
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
        protocol::{wl_pointer::ButtonState, wl_registry},
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    };

    struct State {
        manager: Option<ZwlrVirtualPointerManagerV1>,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for State {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            queue: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
                && interface == ZwlrVirtualPointerManagerV1::interface().name
                && state.manager.is_none()
            {
                state.manager = Some(registry.bind(name, 1, queue, ()));
            }
        }
    }
    delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
    delegate_noop!(State: ignore ZwlrVirtualPointerV1);

    pub fn run() -> Result<(), Box<dyn Error>> {
        if std::env::var("RELAY_PRIVATE_WAYLAND_TEST").as_deref() != Ok("1")
            || std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_SOCKET").is_some()
        {
            return Err("a private Wayland test session is required".into());
        }
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or("missing runtime")?);
        let display = std::env::var("WAYLAND_DISPLAY")?;
        if display.contains('/')
            || runtime.file_name().and_then(|n| n.to_str()) != Some("runtime")
            || !runtime
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("relay-panels-wayland."))
            || !runtime.join("relay-private-test").is_file()
            || std::fs::metadata(&runtime)?.permissions().mode() & 0o077 != 0
            || !std::fs::metadata(runtime.join(&display))?
                .file_type()
                .is_socket()
        {
            return Err("invalid private Wayland socket".into());
        }
        let connection = Connection::connect_to_env()?;
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let _registry = connection.display().get_registry(&handle, ());
        let mut state = State { manager: None };
        queue.roundtrip(&mut state)?;
        let manager = state
            .manager
            .clone()
            .ok_or("virtual pointer protocol unavailable")?;
        let pointer = manager.create_virtual_pointer(None, &handle, ());
        queue.roundtrip(&mut state)?;
        println!("ready");
        io::stdout().flush()?;
        let start = Instant::now();
        for line in io::stdin().lock().lines() {
            let line = line?;
            let words: Vec<_> = line.split_whitespace().collect();
            let time = start.elapsed().as_millis() as u32;
            match words.as_slice() {
                ["move", x, y] => {
                    let (x, y): (u32, u32) = (x.parse()?, y.parse()?);
                    if x >= 1280 || y >= 720 {
                        return Err("pointer outside test output".into());
                    }
                    pointer.motion_absolute(time, x, y, 1280, 720);
                }
                ["down"] => pointer.button(time, 0x110, ButtonState::Pressed),
                ["up"] => pointer.button(time, 0x110, ButtonState::Released),
                _ => return Err("expected move X Y, down or up".into()),
            }
            pointer.frame();
            queue.roundtrip(&mut state)?;
        }
        pointer.destroy();
        manager.destroy();
        connection.flush()?;
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        linux::run()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("the virtual pointer test requires Linux".into())
    }
}
