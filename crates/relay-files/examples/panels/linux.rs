use super::Model;
use gtk::{gdk, prelude::*};
use std::{error::Error, path::PathBuf, rc::Rc};

fn confirm(window: &gtk::ApplicationWindow, message: &str) -> bool {
    let dialog = gtk::MessageDialog::new(
        Some(window),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Question,
        gtk::ButtonsType::YesNo,
        message,
    );
    dialog.set_title("Relay copy confirmation");
    dialog.set_default_response(gtk::ResponseType::No);
    let accepted = dialog.run() == gtk::ResponseType::Yes;
    dialog.close();
    accepted
}

fn show_error(window: &gtk::ApplicationWindow, message: &str) {
    let dialog = gtk::MessageDialog::new(
        Some(window),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Error,
        gtk::ButtonsType::Ok,
        message,
    );
    dialog.run();
    dialog.close();
}

pub fn run(model: Rc<Model>) -> Result<(), Box<dyn Error>> {
    let app = gtk::Application::builder()
        .application_id("org.relay.NativePanelsDemo")
        .build();
    app.connect_activate(move |app| {
        let window = gtk::ApplicationWindow::new(app);
        window.set_title("Relay native panels");
        window.set_default_size(780, 220);
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 10);
        outer.set_border_width(12);
        outer.pack_start(
            &gtk::Label::new(Some(
                "Drag a sample into another panel. Copies require confirmation.",
            )),
            false,
            false,
            0,
        );
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        for (index, panel) in model.panels.iter().enumerate() {
            let target = gtk::EventBox::new();
            let frame = gtk::Frame::new(Some(panel.device));
            let button = gtk::Button::with_label("Drag sample file");
            let file = panel.sample.clone();
            button.connect_button_press_event(move |button, event| {
                if event.button() == 1
                    && let Some(window) = button
                        .toplevel()
                        .and_then(|w| w.downcast::<gtk::ApplicationWindow>().ok())
                    && let Err(error) = drag::start_drag(
                        &window,
                        drag::DragItem::Files(vec![file.clone()]),
                        drag::Image::Raw(include_bytes!("../drag-icon.png").to_vec()),
                        |result, _| eprintln!("Native drag ended with {result:?}"),
                        Default::default(),
                    )
                {
                    eprintln!("Could not start drag: {error}");
                }
                gtk::glib::Propagation::Proceed
            });
            frame.add(&button);
            target.add(&frame);
            let uri = gdk::Atom::intern("text/uri-list");
            target.drag_dest_set(
                gtk::DestDefaults::MOTION | gtk::DestDefaults::HIGHLIGHT,
                &[gtk::TargetEntry::new(
                    "text/uri-list",
                    gtk::TargetFlags::empty(),
                    0,
                )],
                gdk::DragAction::COPY,
            );
            target.connect_drag_drop(move |widget, context, _, _, time| {
                widget.drag_get_data(context, &uri, time);
                true
            });
            let model = model.clone();
            target.connect_drag_data_received(move |widget, context, _, _, data, _, time| {
                let paths: Option<Vec<PathBuf>> = data
                    .uris()
                    .iter()
                    .map(|uri| gtk::gio::File::for_uri(uri).path())
                    .collect();
                let result = paths
                    .as_deref()
                    .ok_or(relay_files::Error::Denied)
                    .and_then(|paths| model.resolve(paths, index));
                let mut success = false;
                if let Some(window) = widget
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::ApplicationWindow>().ok())
                {
                    match result {
                        Ok(selection) if confirm(&window, &model.prompt(&selection)) => {
                            match model.copy(selection) {
                                Ok(()) => {
                                    success = true;
                                    eprintln!("Panel copy completed");
                                }
                                Err(error) => show_error(&window, &error.to_string()),
                            }
                        }
                        Err(error) => show_error(&window, &error.to_string()),
                        _ => (),
                    }
                }
                context.drag_finish(success, false, time);
            });
            row.pack_start(&target, true, true, 0);
        }
        outer.pack_start(&row, true, true, 0);
        window.add(&outer);
        window.connect_key_press_event(|window, event| {
            if event.state().contains(gdk::ModifierType::CONTROL_MASK)
                && event.keyval() == gdk::keys::constants::q
            {
                window.close();
                gtk::glib::Propagation::Stop
            } else {
                gtk::glib::Propagation::Proceed
            }
        });
        window.show_all();
    });
    app.run_with_args(&["relay-native-panels"]);
    Ok(())
}
