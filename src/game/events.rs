//! What Steam tells the game's scripts.

use pulsar_events::gamma::{EventDescriptor, FieldType};
use pulsar_world_registry::ComponentEventRegistration;
use pulsar_world_registry::pulsar_script_vm::{EventDecl, EventField, Type};

/// The overlay opened (`open`) or closed, on the global channel. A game for one
/// player pauses while it is open.
pub(crate) const OVERLAY_CHANGED: &str = "SteamOverlayChanged";
const OPEN: &str = "open";

inventory::submit! {
    ComponentEventRegistration {
        // No component raises it: it is Steam's own.
        class_name: "Steam",
        descriptor: || EventDescriptor::dynamic(OVERLAY_CHANGED, [(OPEN, FieldType::Bool)]),
        declaration: || EventDecl {
            name: OVERLAY_CHANGED.to_owned(),
            fields: vec![EventField::new(OPEN, Type::Bool)],
        },
    }
}

#[cfg(feature = "client")]
pub(crate) fn overlay_changed(hub: &pulsar_events::EventHub, open: bool) {
    use pulsar_events::gamma::{Channel, DynValue};
    let fields = vec![DynValue::Bool(open)];
    if let Err(error) = hub.publish_named(Channel::Global, OVERLAY_CHANGED, fields) {
        tracing::warn!("{OVERLAY_CHANGED} was not published: {error}");
    }
}
