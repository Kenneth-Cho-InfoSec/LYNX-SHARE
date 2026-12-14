//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! This crate owns the non-drawing logic of `src/ui/AutomationUi.cpp` and `src/ui/MaximusCurveEditor.inc`, plus the
//! models they need that `lynx-core` does not carry yet (`cliplinks`, the Keyboard Controller state, X-Y axes, the
//! Maximus curve shapes). The event editor's model is already in `lynx-platform::event_editor`, so it is not
//! duplicated here; `event_rules` only completes a rule that port misses.

pub mod automation;
pub mod clip_links;
pub mod controllers;
pub mod curve_editor;
pub mod editor;
pub mod event_rules;
pub mod host;
pub mod maximus_state;
pub mod menus;
pub mod modulation;
pub mod notifications;
pub mod plugin_params;
pub mod point_edit;
pub mod target_links;
pub mod widgets;
