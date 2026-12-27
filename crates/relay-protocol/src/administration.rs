//! Bounded, typed server administration requests. The host resolves all commands.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Containers,
    Compose,
    Images,
    Volumes,
    Systemd,
    WindowsServices,
    ScheduledTasks,
    Shortcuts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdminRequest {
    List {
        kind: Kind,
    },
    Logs {
        kind: Kind,
        id: String,
    },
    Act {
        kind: Kind,
        id: String,
        action: Action,
        confirmed: bool,
    },
    RunShortcut {
        id: String,
        confirmed: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub name: String,
    pub state: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdminResponse {
    Items { items: Vec<Item> },
    Text { text: String },
    Completed,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn administration_messages_round_trip_on_the_wire() {
        let request = AdminRequest::Act {
            kind: Kind::Containers,
            id: "web".into(),
            action: Action::Restart,
            confirmed: true,
        };
        let bytes = postcard::to_allocvec(&request).unwrap();
        assert_eq!(
            postcard::from_bytes::<AdminRequest>(&bytes).unwrap(),
            request
        );
        let response = AdminResponse::Items {
            items: vec![Item {
                id: "web".into(),
                name: "Web".into(),
                state: "running".into(),
                detail: String::new(),
            }],
        };
        let bytes = postcard::to_allocvec(&response).unwrap();
        assert_eq!(
            postcard::from_bytes::<AdminResponse>(&bytes).unwrap(),
            response
        );
    }
}
