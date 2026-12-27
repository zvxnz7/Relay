//! Clipboard selection notifications through standard Wayland data-control protocols.
//! No clipboard payload is requested by this monitor.
use crate::{Error, Result};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    os::unix::net::UnixStream,
    sync::mpsc::SyncSender,
    thread::{self, JoinHandle},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
    protocol::{wl_registry, wl_seat::WlSeat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as ext_device, ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as wlr_device,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
};

struct State {
    seat: Option<WlSeat>,
    ext: Option<ExtDataControlManagerV1>,
    wlr: Option<ZwlrDataControlManagerV1>,
    events: SyncSender<()>,
    finished: bool,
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
            name,
            interface,
            version,
        } = event
        {
            if interface == WlSeat::interface().name && version >= 2 && state.seat.is_none() {
                state.seat = Some(registry.bind(name, 2, queue, ()));
            } else if interface == ExtDataControlManagerV1::interface().name && state.ext.is_none()
            {
                state.ext = Some(registry.bind(name, 1, queue, ()));
            } else if interface == ZwlrDataControlManagerV1::interface().name && state.wlr.is_none()
            {
                state.wlr = Some(registry.bind(name, version.min(2), queue, ()));
            }
        }
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore ExtDataControlManagerV1);
delegate_noop!(State: ignore ZwlrDataControlManagerV1);
delegate_noop!(State: ignore ExtDataControlOfferV1);
delegate_noop!(State: ignore ZwlrDataControlOfferV1);

// Offers contain MIME types only. Destroy them without requesting data.
// Both protocols have distinct event enums with the same selection semantics.
macro_rules! device_events {
    ($event:expr, $state:ident, $events:ident) => {
        match $event {
            $events::Selection { id } => {
                if let Some(offer) = id {
                    offer.destroy();
                }
                let _ = $state.events.try_send(());
            }
            $events::PrimarySelection { id: Some(offer) } => offer.destroy(),
            $events::Finished => $state.finished = true,
            _ => (),
        }
    };
}

macro_rules! impl_device {
    ($device:ty, $offer:ty, $events:ident, $opcode:path) => {
        impl Dispatch<$device, ()> for State {
            fn event(
                state: &mut Self,
                _: &$device,
                event: <$device as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                device_events!(event, state, $events);
            }
            event_created_child!(State, $device, [$opcode => ($offer, ())]);
        }
    };
}

use ext_device::Event as ExtEvent;
use wlr_device::Event as WlrEvent;
impl_device!(
    ext_device::ExtDataControlDeviceV1,
    ExtDataControlOfferV1,
    ExtEvent,
    ext_device::EVT_DATA_OFFER_OPCODE
);
impl_device!(
    wlr_device::ZwlrDataControlDeviceV1,
    ZwlrDataControlOfferV1,
    WlrEvent,
    wlr_device::EVT_DATA_OFFER_OPCODE
);

pub(crate) fn start(events: SyncSender<()>) -> Result<(UnixStream, JoinHandle<()>)> {
    let connection = Connection::connect_to_env().map_err(|_| Error::Native)?;
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let _registry = connection.display().get_registry(&handle, ());
    let mut state = State {
        seat: None,
        ext: None,
        wlr: None,
        events,
        finished: false,
    };
    queue.roundtrip(&mut state).map_err(|_| Error::Native)?;
    let seat = state.seat.as_ref().ok_or(Error::Native)?;
    // Keep the selected device alive until the worker exits.
    enum Device {
        Ext(ext_device::ExtDataControlDeviceV1),
        Wlr(wlr_device::ZwlrDataControlDeviceV1),
    }
    let device = if let Some(manager) = &state.ext {
        Device::Ext(manager.get_data_device(seat, &handle, ()))
    } else if let Some(manager) = &state.wlr {
        Device::Wlr(manager.get_data_device(seat, &handle, ()))
    } else {
        return Err(Error::Native);
    };
    queue.roundtrip(&mut state).map_err(|_| Error::Native)?;
    if state.finished {
        return Err(Error::Native);
    }
    let (stop, wake) = UnixStream::pair().map_err(|_| Error::Native)?;
    let worker = thread::spawn(move || {
        loop {
            if queue.dispatch_pending(&mut state).is_err()
                || state.finished
                || connection.flush().is_err()
            {
                break;
            }
            let Some(guard) = queue.prepare_read() else {
                continue;
            };
            let mut fds = [
                PollFd::from_borrowed_fd(guard.connection_fd(), PollFlags::IN),
                PollFd::new(&wake, PollFlags::IN),
            ];
            if let Err(error) = poll(&mut fds, None) {
                if error == rustix::io::Errno::INTR {
                    continue;
                }
                break;
            }
            let stopping = !fds[1].revents().is_empty();
            let readable = fds[0].revents().contains(PollFlags::IN);
            if stopping || !readable || guard.read().is_err() {
                break;
            }
        }
        match device {
            Device::Ext(device) => device.destroy(),
            Device::Wlr(device) => device.destroy(),
        }
    });
    Ok((stop, worker))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated ext-only Wayland compositor"]
    fn ext_only_registry() {
        assert_eq!(
            std::env::var("RELAY_PRIVATE_CLIPBOARD_TEST").as_deref(),
            Ok("1")
        );
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        assert!(std::env::var_os("DISPLAY").is_none());
        let connection = Connection::connect_to_env().unwrap();
        let mut queue = connection.new_event_queue();
        let handle = queue.handle();
        let _registry = connection.display().get_registry(&handle, ());
        let (events, _) = std::sync::mpsc::sync_channel(1);
        let mut state = State {
            seat: None,
            ext: None,
            wlr: None,
            events,
            finished: false,
        };
        queue.roundtrip(&mut state).unwrap();
        assert!(state.seat.is_some(), "no seat advertised");
        assert!(state.ext.is_some(), "ext data control not advertised");
        assert!(state.wlr.is_none(), "wlr data control is also advertised");
    }
}
