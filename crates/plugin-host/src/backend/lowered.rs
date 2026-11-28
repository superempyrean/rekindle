//! Trees drawn as panels: what [`ClientBackend::show_tree`] and
//! [`ClientBackend::close_tree`] do for a backend without a tree renderer
//! of its own.

use super::ClientBackend;
use crate::model::{ElementInsert, ElementOp, Panel, RootKind, TreeRoot, UiError, UiOp, lower};

fn panel(root: &TreeRoot) -> Panel {
    Panel {
        id: root.surface.clone(),
        title: root.title(),
        elements: lower(&root.view),
    }
}

/// Draw `root` as panel elements, as [`ClientBackend::show_tree`]'s default
/// does. A backend that draws some roots itself hands it the others.
pub fn show<B: ClientBackend + ?Sized>(
    b: &mut B,
    plugin: &str,
    root: &TreeRoot,
) -> Result<(), UiError> {
    match &root.kind {
        // A popout is drawn as a modal until a platform draws popouts.
        RootKind::Modal | RootKind::Popout { .. } => b.show_modal(plugin, panel(root)),
        RootKind::Page | RootKind::PickerTab { .. } => b.show_panel(plugin, panel(root)),
        RootKind::SettingsExtra => {
            return b.ui_update(
                plugin,
                UiOp::SetSettingsExtra {
                    elements: lower(&root.view),
                },
            );
        }
        RootKind::Accessory { message } => {
            return b.ui_update(
                plugin,
                UiOp::SetMessageAccessory {
                    message: *message,
                    elements: Some(lower(&root.view)),
                },
            );
        }
        RootKind::ProfileSection { section, user } => {
            b.set_profile_section(plugin, section, *user, lower(&root.view));
        }
        // Drawn in the generated settings page, which a backend without
        // trees doesn't draw.
        RootKind::SettingsField { .. } | RootKind::Settings => {}
        RootKind::Element { name, place } => {
            return b.element_update(
                plugin,
                ElementOp::Insert(ElementInsert {
                    id: insert_id(root),
                    name: name.clone(),
                    place: *place,
                    elements: lower(&root.view),
                }),
            );
        }
    }
    Ok(())
}

/// Take down what [`show`] drew for `root`.
pub fn close<B: ClientBackend + ?Sized>(b: &mut B, plugin: &str, root: &TreeRoot) {
    match &root.kind {
        RootKind::Modal | RootKind::Popout { .. } => b.close_modal(plugin),
        RootKind::Page | RootKind::PickerTab { .. } => b.remove_panel(plugin, &root.surface),
        RootKind::SettingsExtra => {
            let _ = b.ui_update(
                plugin,
                UiOp::SetSettingsExtra {
                    elements: Vec::new(),
                },
            );
        }
        RootKind::Accessory { message } => {
            let _ = b.ui_update(
                plugin,
                UiOp::SetMessageAccessory {
                    message: *message,
                    elements: None,
                },
            );
        }
        RootKind::ProfileSection { section, user } => {
            b.set_profile_section(plugin, section, *user, Vec::new());
        }
        RootKind::SettingsField { .. } | RootKind::Settings => {}
        RootKind::Element { .. } => {
            let _ = b.element_update(
                plugin,
                ElementOp::Remove {
                    id: insert_id(root),
                },
            );
        }
    }
}

/// The insert id of an element root: its surface without `insert:`.
fn insert_id(root: &TreeRoot) -> String {
    root.surface
        .strip_prefix("insert:")
        .unwrap_or(&root.surface)
        .to_string()
}
