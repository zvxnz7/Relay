//! Opt-in native drag-out demonstration using only a temporary synthetic file.
use std::{error::Error, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    if !std::env::args().any(|arg| arg == "--confirm-drag") {
        return Err("pass --confirm-drag to open the native drag demonstration".into());
    }
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("Relay sample.txt");
    std::fs::write(&file, "Synthetic Relay drag demonstration.\n")?;
    run(file.canonicalize()?)?;
    // Keep the source alive until the host window closes.
    temp.close()?;
    Ok(())
}

fn preview() -> drag::Image {
    drag::Image::Raw(include_bytes!("drag-icon.png").to_vec())
}

#[cfg(target_os = "linux")]
fn run(file: PathBuf) -> Result<(), Box<dyn Error>> {
    use gtk::prelude::*;

    let app = gtk::Application::builder()
        .application_id("org.relay.NativeDragDemo")
        .build();
    app.connect_activate(move |app| {
        let window = gtk::ApplicationWindow::new(app);
        window.set_title("Relay native drag demo");
        window.set_default_size(360, 140);
        let button = gtk::Button::with_label("Drag the synthetic sample file");
        let file = file.clone();
        button.connect_button_press_event(move |button, event| {
            if event.button() == Some(1) {
                if let Some(window) = button
                    .toplevel()
                    .and_then(|widget| widget.downcast::<gtk::ApplicationWindow>().ok())
                {
                    if let Err(error) = drag::start_drag(
                        &window,
                        drag::DragItem::Files(vec![file.clone()]),
                        preview(),
                        |result, _| eprintln!("Drag ended with {result:?}"),
                        Default::default(),
                    ) {
                        eprintln!("Could not start drag: {error}");
                    }
                }
            }
            gtk::glib::Propagation::Proceed
        });
        window.add(&button);
        window.show_all();
    });
    app.run();
    Ok(())
}

#[cfg(windows)]
fn run(file: PathBuf) -> Result<(), Box<dyn Error>> {
    use tao::{
        event::{ElementState, Event, MouseButton, WindowEvent},
        event_loop::{ControlFlow, EventLoop},
        platform::run_return::EventLoopExtRunReturn,
        window::WindowBuilder,
    };

    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("Relay native drag demo — drag from this window")
        .build(&event_loop)?;
    let exit_code = event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent { event, .. } = event {
            match event {
                WindowEvent::CloseRequested => *control_flow = ControlFlow::Exit,
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Left,
                    ..
                } => {
                    if let Err(error) = drag::start_drag(
                        &window,
                        drag::DragItem::Files(vec![file.clone()]),
                        preview(),
                        |result, _| eprintln!("Drag ended with {result:?}"),
                        Default::default(),
                    ) {
                        eprintln!("Could not start drag: {error}");
                    }
                }
                _ => {}
            }
        }
    });
    if exit_code != 0 {
        return Err(format!("event loop exited with code {exit_code}").into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn run(_: PathBuf) -> Result<(), Box<dyn Error>> {
    Err("native drag is supported on Windows and Linux only".into())
}
