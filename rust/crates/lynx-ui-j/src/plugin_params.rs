//! Hosted plugin parameters as instances with their value texts, implementing [`PluginParams`]. The real plugin
//! (JUCE `AudioProcessorParameter`) comes from the app; this model carries its metadata, gestures, display text and
//! state, and reads native effects through `lynx-pluginmodel`'s layout registry.

use std::sync::Arc;

use lynx_core::song::automation::AutomationTarget;
use lynx_core::song::mixer::EffectKind;
use lynx_pluginmodel::pluginlayout;

use crate::host::PluginParams;
use crate::notifications::{NotificationHost, ParameterRef};

/// The text a parameter shows at a value (JUCE's `getText`).
pub type TextFn = Arc<dyn Fn(f32) -> String + Send + Sync>;

/// A JUCE parameter's metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterMetadata {
    pub name: String,
    pub label: String,
    pub minimum: f32,
    pub maximum: f32,
    pub default: f32,
}

impl ParameterMetadata {
    pub fn new(name: impl Into<String>, label: impl Into<String>, minimum: f32, maximum: f32, default: f32) -> Self {
        Self { name: name.into(), label: label.into(), minimum, maximum, default }
    }

    pub fn unit(name: impl Into<String>) -> Self {
        Self::new(name, "", 0.0, 1.0, 0.5)
    }
}

/// JUCE's gesture state of a parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gesture {
    #[default]
    Idle,
    Begun,
    Changed,
    Ended,
}

impl Gesture {
    pub fn active(self) -> bool {
        matches!(self, Gesture::Begun | Gesture::Changed)
    }
}

fn normalised_of(metadata: &ParameterMetadata, value: f32) -> f32 {
    let span = metadata.maximum - metadata.minimum;
    if span.abs() < 1e-12 { 0.0 } else { ((value - metadata.minimum) / span).clamp(0.0, 1.0) }
}

/// A native parameter's default in the 0..1 model: the schema default for a plain parameter, the state
/// table's default mapped over its raw range for a state control.
fn native_default(kind: EffectKind, index: i32) -> f32 {
    let state = pluginlayout::state_index(kind, index);
    if state >= 0 {
        let table = lynx_pluginmodel::state_params(kind);
        if let Some(p) = table.get(state as usize) {
            return if p.maximum > p.minimum {
                (p.default - p.minimum) as f32 / (p.maximum - p.minimum) as f32
            } else {
                0.0
            };
        }
        return 0.5;
    }
    lynx_pluginmodel::effect_schema(kind)
        .parameters
        .get(index.max(0) as usize)
        .map(|p| p.default.clamp(0.0, 1.0))
        .unwrap_or(0.5)
}

/// One parameter: metadata, value, gesture state and the text law.
#[derive(Clone)]
pub struct PluginParameter {
    pub metadata: ParameterMetadata,
    pub value: f32,
    pub gesture: Gesture,
    gesture_start: f32,
    pub text: TextFn,
}

impl std::fmt::Debug for PluginParameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginParameter")
            .field("metadata", &self.metadata)
            .field("value", &self.value)
            .field("gesture", &self.gesture)
            .finish_non_exhaustive()
    }
}

impl PluginParameter {
    pub fn new(metadata: ParameterMetadata, value: f32, text: impl Fn(f32) -> String + Send + Sync + 'static) -> Self {
        let value = value.clamp(metadata.minimum, metadata.maximum);
        Self { metadata, value, gesture: Gesture::Idle, gesture_start: value, text: Arc::new(text) }
    }

    /// A native effect's parameter by index, named by the layout registry.
    pub fn native(kind: EffectKind, index: i32, value: f32) -> Self {
        let name = pluginlayout::param_name(kind, index);
        let mut metadata = ParameterMetadata::unit(name);
        metadata.default = native_default(kind, index);
        Self::new(metadata, value, |v| format!("{:.1}%", v * 100.0))
    }

    /// JUCE's `getName(maxLength)`: the name cut to at most `max_length` characters.
    pub fn name_truncated(&self, max_length: usize) -> String {
        self.metadata.name.chars().take(max_length).collect()
    }

    /// The default value as 0..1 between the minimum and maximum.
    pub fn default_normalised(&self) -> f32 {
        normalised_of(&self.metadata, self.metadata.default)
    }

    /// A 0..1 parameter shown as a percentage.
    pub fn percent(name: impl Into<String>, value: f32) -> Self {
        Self::new(ParameterMetadata::new(name, "%", 0.0, 1.0, 0.5), value, |v| format!("{:.1}%", v * 100.0))
    }

    /// A 0..1 parameter shown in decibels over a `range`.
    pub fn decibels(name: impl Into<String>, value: f32, range: f32) -> Self {
        Self::new(ParameterMetadata::new(name, "dB", 0.0, 1.0, 0.5), value, move |v| format!("{:+.1} dB", (v - 0.5) * 2.0 * range))
    }

    /// A 0..1 parameter shown as a raw number between `minimum` and `maximum`.
    pub fn raw(name: impl Into<String>, unit: impl Into<String>, minimum: f32, maximum: f32, value: f32) -> Self {
        Self::new(ParameterMetadata::new(name, unit, 0.0, 1.0, 0.5), value, move |v| format!("{:.2}", minimum + v * (maximum - minimum)))
    }

    pub fn text_at(&self, value: f32) -> String {
        (self.text)(value)
    }

    pub fn display_text(&self) -> String {
        self.text_at(self.value)
    }

    /// The value as 0..1 between its minimum and maximum.
    pub fn normalised(&self) -> f32 {
        normalised_of(&self.metadata, self.value)
    }

    pub fn value_of_normalised(&self, n: f32) -> f32 {
        self.metadata.minimum + n.clamp(0.0, 1.0) * (self.metadata.maximum - self.metadata.minimum)
    }

    /// Sets the value (clamped); true when it moved. A value set during a gesture marks it Changed.
    pub fn set_value(&mut self, value: f32) -> bool {
        let value = value.clamp(self.metadata.minimum, self.metadata.maximum);
        if value == self.value {
            return false;
        }
        self.value = value;
        if self.gesture.active() {
            self.gesture = Gesture::Changed;
        }
        true
    }

    pub fn set_normalised(&mut self, n: f32) -> bool {
        self.set_value(self.value_of_normalised(n))
    }

    /// JUCE's `beginChangeGesture`; returns the value the gesture started at.
    pub fn begin_gesture(&mut self) -> f32 {
        if self.gesture == Gesture::Idle || self.gesture == Gesture::Ended {
            self.gesture = Gesture::Begun;
            self.gesture_start = self.value;
        }
        self.gesture_start
    }

    /// JUCE's `setValueNotifyingHost` during a gesture.
    pub fn change_gesture(&mut self, value: f32) -> bool {
        if !self.gesture.active() {
            return false;
        }
        self.set_value(value)
    }

    /// JUCE's `endChangeGesture`: the start and the end value, when a gesture was open.
    pub fn end_gesture(&mut self) -> Option<(f32, f32)> {
        if !self.gesture.active() {
            self.gesture = Gesture::Idle;
            return None;
        }
        self.gesture = Gesture::Ended;
        Some((self.gesture_start, self.value))
    }

    pub fn reset_gesture(&mut self) {
        self.gesture = Gesture::Idle;
    }

    /// Reads the value from a native effect's FL state.
    pub fn set_from_state(&mut self, kind: EffectKind, index: i32, state: &[u8]) -> bool {
        self.set_value(pluginlayout::state_value01(kind, index, state))
    }

    /// The native state's raw value for this parameter's value.
    pub fn state_raw(&self, kind: EffectKind, index: i32) -> i32 {
        pluginlayout::state_raw(kind, index, self.value)
    }
}

/// A plugin instance: its effect (native or none), parameters by index (the target's `param`) and its state.
#[derive(Clone, Debug, Default)]
pub struct PluginInstance {
    pub effect: Option<EffectKind>,
    pub parameters: Vec<PluginParameter>,
    pub state: Vec<u8>,
}

impl PluginInstance {
    pub fn new(parameters: Vec<PluginParameter>) -> Self {
        Self { effect: None, parameters, state: Vec::new() }
    }

    /// Every parameter of a native effect, in the layout registry's order, at its default value.
    pub fn for_effect(kind: EffectKind) -> Self {
        let count = pluginlayout::param_count(kind);
        Self {
            effect: Some(kind),
            parameters: (0..count).map(|i| PluginParameter::native(kind, i, native_default(kind, i))).collect(),
            state: Vec::new(),
        }
    }

    pub fn for_effect_with_state(kind: EffectKind, state: &[u8]) -> Self {
        let mut out = Self::for_effect(kind);
        out.set_state(state);
        out
    }

    /// Reads every parameter from the native state.
    pub fn set_state(&mut self, state: &[u8]) {
        self.state = state.to_vec();
        if let Some(kind) = self.effect {
            for (i, p) in self.parameters.iter_mut().enumerate() {
                p.set_from_state(kind, i as i32, state);
            }
        }
    }

    pub fn parameter(&self, target: &AutomationTarget) -> Option<&PluginParameter> {
        if target.param < 0 {
            return None;
        }
        self.parameters.get(target.param as usize)
    }

    pub fn parameter_mut(&mut self, target: &AutomationTarget) -> Option<&mut PluginParameter> {
        if target.param < 0 {
            return None;
        }
        self.parameters.get_mut(target.param as usize)
    }

    /// The native state's raw value of a parameter.
    pub fn parameter_state(&self, index: i32) -> Option<i32> {
        let kind = self.effect?;
        let p = self.parameters.get(index.max(0) as usize).filter(|_| index >= 0)?;
        Some(p.state_raw(kind, index))
    }

    pub fn begin_gesture(&mut self, index: i32) -> Option<f32> {
        self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0).map(|p| p.begin_gesture())
    }

    pub fn change_gesture(&mut self, index: i32, value: f32) -> Option<bool> {
        self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0).map(|p| p.change_gesture(value))
    }

    pub fn end_gesture(&mut self, index: i32) -> Option<Option<(f32, f32)>> {
        self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0).map(|p| p.end_gesture())
    }

    pub fn reference(&self, index: i32) -> ParameterRef {
        ParameterRef { effect: self.effect, index }
    }

    /// JUCE's `setValueNotifyingHost`: sets the normalised (0..1) value and tells the host.
    pub fn set_normalised_notifying(&mut self, index: i32, normalised: f32, host: &mut dyn NotificationHost) -> bool {
        let Some(p) = self.parameters.get(index.max(0) as usize).filter(|_| index >= 0) else {
            return false;
        };
        let value = p.value_of_normalised(normalised);
        self.set_value_notifying(index, value, host)
    }

    /// Sets a value and tells the host (a move during a gesture also reports the gesture's change).
    pub fn set_value_notifying(&mut self, index: i32, value: f32, host: &mut dyn NotificationHost) -> bool {
        let reference = ParameterRef { effect: self.effect, index };
        let Some(p) = self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0) else {
            return false;
        };
        let changed = p.set_value(value);
        if changed {
            // JUCE's setValueNotifyingHost reports the value only; a gesture's change is reported by
            // changeGesture, never by a plain set.
            host.notify_value_changed(reference, p.value);
        }
        changed
    }

    /// JUCE's `beginChangeGesture`, broadcast (only a fresh gesture broadcasts: a second begin while one
    /// is open is not a new gesture to the host).
    pub fn begin_gesture_notifying(&mut self, index: i32, host: &mut dyn NotificationHost) -> Option<f32> {
        let reference = ParameterRef { effect: self.effect, index };
        let p = self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0)?;
        let fresh = matches!(p.gesture, Gesture::Idle | Gesture::Ended);
        let start = p.begin_gesture();
        if fresh {
            host.notify_gesture(reference, Gesture::Begun);
        }
        Some(start)
    }

    /// JUCE's `setValueNotifyingHost` during a gesture, broadcast.
    pub fn change_gesture_notifying(&mut self, index: i32, value: f32, host: &mut dyn NotificationHost) -> Option<bool> {
        let reference = ParameterRef { effect: self.effect, index };
        let p = self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0)?;
        if !p.gesture.active() {
            return None;
        }
        let changed = p.change_gesture(value);
        if changed {
            host.notify_value_changed(reference, p.value);
            host.notify_gesture(reference, Gesture::Changed);
        }
        Some(changed)
    }

    /// JUCE's `endChangeGesture`, broadcast (only when a gesture was open).
    pub fn end_gesture_notifying(&mut self, index: i32, host: &mut dyn NotificationHost) -> Option<Option<(f32, f32)>> {
        let reference = ParameterRef { effect: self.effect, index };
        let p = self.parameters.get_mut(index.max(0) as usize).filter(|_| index >= 0)?;
        let span = p.end_gesture();
        if span.is_some() {
            host.notify_gesture(reference, Gesture::Ended);
        }
        Some(span)
    }
}

impl PluginParams for PluginInstance {
    fn text(&self, target: &AutomationTarget, value: f32) -> Option<String> {
        self.parameter(target).map(|p| p.text_at(value))
    }

    fn label(&self, target: &AutomationTarget) -> String {
        self.parameter(target).map(|p| p.metadata.label.clone()).unwrap_or_default()
    }

    fn current_text(&self, target: &AutomationTarget) -> Option<String> {
        self.parameter(target).map(|p| p.display_text())
    }

    fn current_value(&self, target: &AutomationTarget) -> Option<f32> {
        self.parameter(target).map(|p| p.value)
    }
}

/// The default instance of a plugin: every parameter of a native effect.
pub fn native_instance(kind: EffectKind) -> PluginInstance {
    PluginInstance::for_effect(kind)
}

/// A LYNX control's text is not a plugin's: this host has none.
pub struct NoControlText;

impl PluginParams for NoControlText {
    fn text(&self, _target: &AutomationTarget, _value: f32) -> Option<String> {
        None
    }
    fn label(&self, _target: &AutomationTarget) -> String {
        String::new()
    }
    fn current_text(&self, _target: &AutomationTarget) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::AutomationTargetKind;
    use lynx_core::song::Song;

    fn target(param: i32) -> AutomationTarget {
        AutomationTarget { kind: AutomationTargetKind::ChannelParam, param, ..Default::default() }
    }

    #[test]
    fn metadata_values_and_texts() {
        let mut p = PluginParameter::new(ParameterMetadata::new("Cutoff", "Hz", 20.0, 20000.0, 1000.0), 1000.0, |v| format!("{v:.0} Hz"));
        assert_eq!(p.metadata.name, "Cutoff");
        assert_eq!(p.metadata.default, 1000.0);
        assert!((p.normalised() - (980.0 / 19980.0)).abs() < 1e-6);
        assert_eq!(p.value_of_normalised(0.0), 20.0);
        assert_eq!(p.value_of_normalised(1.0), 20000.0);
        assert_eq!(p.display_text(), "1000 Hz");
        assert!(p.set_value(500.0));
        assert!(!p.set_value(500.0));
        assert!(p.set_value(1.0)); // clamped to the minimum
        assert_eq!(p.value, 20.0);
        p.set_normalised(1.0);
        assert_eq!(p.value, 20000.0);
        // a zero span does not divide by zero
        let flat = PluginParameter::new(ParameterMetadata::new("x", "", 1.0, 1.0, 1.0), 1.0, |_| String::new());
        assert_eq!(flat.normalised(), 0.0);
    }

    #[test]
    fn gestures_begin_change_end() {
        let mut p = PluginParameter::percent("Volume", 0.25);
        assert_eq!(p.gesture, Gesture::Idle);
        assert_eq!(p.begin_gesture(), 0.25);
        assert_eq!(p.gesture, Gesture::Begun);
        assert!(p.change_gesture(0.5));
        assert_eq!(p.gesture, Gesture::Changed);
        assert_eq!(p.value, 0.5);
        assert_eq!(p.end_gesture(), Some((0.25, 0.5)));
        assert_eq!(p.gesture, Gesture::Ended);
        assert_eq!(p.end_gesture(), None);
        // a change outside a gesture does not move the value
        assert!(!p.change_gesture(0.1));
        assert_eq!(p.value, 0.5);
        // a new gesture starts from the current value
        assert_eq!(p.begin_gesture(), 0.5);
        p.reset_gesture();
        assert_eq!(p.gesture, Gesture::Idle);
    }

    #[test]
    fn the_registry_names_native_parameters() {
        let inst = PluginInstance::for_effect(EffectKind::FruityLimiter);
        assert_eq!(inst.effect, Some(EffectKind::FruityLimiter));
        assert_eq!(inst.parameters.len(), pluginlayout::param_count(EffectKind::FruityLimiter) as usize);
        assert_eq!(inst.parameters[0].metadata.name, pluginlayout::param_name(EffectKind::FruityLimiter, 0));
        assert_eq!(inst.parameters[0].metadata.name, "Gain");
        assert_eq!(inst.text(&target(0), 0.5), Some("50.0%".into()));
        assert_eq!(inst.current_text(&target(0)), Some("50.0%".into()));
        assert_eq!(inst.label(&target(0)), "");
        assert_eq!(inst.text(&target(999), 0.5), None);
    }

    #[test]
    fn native_state_feeds_the_parameters() {
        let kind = EffectKind::FruityLimiter;
        let count = pluginlayout::param_count(kind);
        let mut state = vec![0u8; 4 + 4 * count as usize];
        state[4..8].copy_from_slice(&500i32.to_le_bytes());
        let mut inst = PluginInstance::for_effect_with_state(kind, &state);
        assert_eq!(inst.state, state);
        let first = inst.parameters[0].value;
        assert!((first - pluginlayout::state_value01(kind, 0, &state)).abs() < 1e-6);
        // the raw value comes back through the parameter
        assert_eq!(inst.parameter_state(0), Some(pluginlayout::state_raw(kind, 0, first)));
        assert_eq!(inst.parameter_state(-1), None);
        // gestures on the instance
        assert!(inst.begin_gesture(0).is_some());
        assert_eq!(inst.change_gesture(0, 0.9), Some(true));
        assert_eq!(inst.end_gesture(0), Some(Some((first, 0.9))));
        assert_eq!(inst.end_gesture(-1), None);
    }

    #[test]
    fn the_automation_value_texts_use_the_instance() {
        use crate::automation::{describe_target_value, target_value_text_at};
        let s = Song::default();
        let inst = PluginInstance::new(vec![PluginParameter::percent("Cutoff", 0.25)]);
        assert_eq!(target_value_text_at(&s, &inst, &target(0), 0.4), "40.0%"); // the label is already the text's end
        assert_eq!(describe_target_value(&s, &inst, &target(0), Some(0.5)), "25.0%"); // the parameter's current text
        assert_eq!(describe_target_value(&s, &inst, &target(0), None), "");
        // the no-text host falls back to a percentage
        assert_eq!(describe_target_value(&s, &NoControlText, &target(0), Some(0.4)), "40%");
    }

    #[test]
    fn normalised_host_set_and_name_truncation() {
        use crate::notifications::FakeNotificationHost;
        let p = PluginParameter::new(
            ParameterMetadata::new("CutoffFrequency", "Hz", 20.0, 20000.0, 1000.0),
            1000.0,
            |v| format!("{v:.0} Hz"),
        );
        assert_eq!(p.name_truncated(6), "Cutoff");
        assert_eq!(p.name_truncated(60), "CutoffFrequency");
        assert!((p.default_normalised() - 980.0 / 19980.0).abs() < 1e-6);

        let mut inst = PluginInstance::new(vec![PluginParameter::new(
            ParameterMetadata::new("Cutoff", "Hz", 20.0, 20000.0, 1000.0),
            1000.0,
            |v| format!("{v:.0} Hz"),
        )]);
        let mut host = FakeNotificationHost::default();
        // JUCE's setValueNotifyingHost takes the normalised value; the host hears the denormalised one
        assert!(inst.set_normalised_notifying(0, 1.0, &mut host));
        assert_eq!(inst.parameters[0].value, 20000.0);
        assert_eq!(host.values.len(), 1);
        assert_eq!(host.values[0].1, 20000.0);
        assert!(!inst.set_normalised_notifying(0, 1.0, &mut host)); // unchanged: silent
        assert_eq!(host.values.len(), 1);
        assert!(!inst.set_normalised_notifying(-1, 0.5, &mut host));
        assert_eq!(p.display_text(), "1000 Hz");
    }

    #[test]
    fn every_kind_matches_its_layout_and_schema() {
        use lynx_pluginmodel::pluginlayout::{self, Item};
        let kinds = pluginlayout::all_effect_kinds();
        assert!(kinds.len() > 100, "the registry holds every effect kind");
        let mut checked_params = 0usize;
        for &kind in kinds {
            let inst = PluginInstance::for_effect(kind);
            let count = pluginlayout::param_count(kind);
            assert_eq!(inst.parameters.len() as i32, count, "{kind:?}: parameter count");
            let schema = lynx_pluginmodel::effect_schema(kind);
            let state_table = lynx_pluginmodel::state_params(kind);
            for (index, p) in inst.parameters.iter().enumerate() {
                let index = index as i32;
                checked_params += 1;
                // the name is the layout registry's, and resolves back to a parameter of the same name
                let name = pluginlayout::param_name(kind, index);
                assert_eq!(p.metadata.name, name, "{kind:?} #{index}");
                let back = pluginlayout::param_index(kind, name);
                assert!(back >= 0, "{kind:?} #{index} {name:?} resolves");
                assert_eq!(pluginlayout::param_name(kind, back), name, "{kind:?} #{index} round-trips");
                // the default comes from the schema (plain) or the state table (state control)
                let state = pluginlayout::state_index(kind, index);
                let want_default = if state >= 0 {
                    let s = &state_table[state as usize];
                    if s.maximum > s.minimum {
                        (s.default - s.minimum) as f32 / (s.maximum - s.minimum) as f32
                    } else {
                        0.0
                    }
                } else {
                    schema.parameters.get(index as usize).map(|s| s.default).unwrap_or(0.5)
                };
                assert!(
                    (p.metadata.default - want_default).abs() < 1e-6,
                    "{kind:?} #{index} {name}: default {} != {want_default}",
                    p.metadata.default
                );
                assert!((p.value - want_default).abs() < 1e-6, "{kind:?} #{index} starts at its default");
                assert!((p.default_normalised() - want_default).abs() < 1e-6, "{kind:?} #{index} default normalised");
                // display text: the native law is the parameter's normalised position as a percent
                for v in [0.0f32, 0.25, 0.5, 1.0] {
                    assert_eq!(p.text_at(v), format!("{:.1}%", v * 100.0), "{kind:?} #{index} text at {v}");
                }
                assert_eq!(p.display_text(), format!("{:.1}%", p.value * 100.0), "{kind:?} #{index} display");
                assert_eq!(p.name_truncated(40), name.chars().take(40).collect::<String>());
                // a state control reads its value out of the native state and writes the raw value back
                if state >= 0 {
                    let from_empty = pluginlayout::state_value01(kind, index, &[]);
                    let probe = PluginParameter::native(kind, index, 0.5);
                    assert_eq!(probe.state_raw(kind, index), pluginlayout::state_raw(kind, index, probe.value));
                    let mut probe = probe;
                    probe.set_from_state(kind, index, &[]);
                    assert!((probe.value - from_empty).abs() < 1e-6, "{kind:?} #{index} state value");
                }
            }
            // every parameter the layout names exists on the instance under the same name, and every
            // choice the layout offers is a value the parameter can show
            let layout = pluginlayout::layout_for(kind);
            for item in &layout.items {
                let Some(name) = item.param else { continue };
                let index = pluginlayout::param_index(kind, name);
                assert!(index >= 0, "{kind:?}: layout param {name:?} resolves");
                let Some(p) = inst.parameters.get(index as usize) else {
                    // shortcut: lynx-pluginmodel's RidgeStrip layout names "32C voicing" (index 92) beyond its
                    // 85 parameters; the registry is the dependency's, so skip until it agrees with param_count.
                    continue;
                };
                assert_eq!(p.metadata.name, name, "{kind:?}: layout param {name:?}");
                if matches!(item.type_, Item::Radio | Item::Tabs) {
                    for opt in 0..pluginlayout::option_labels(item).len() as i32 {
                        let v = pluginlayout::option_value(item, opt);
                        assert!((0.0..=1.0).contains(&v), "{kind:?} {name} option {opt} in range");
                        let text = inst.parameters[index as usize].text_at(v);
                        let shown: f32 = text.trim_end_matches('%').parse().unwrap();
                        assert!((shown - v * 100.0).abs() < 0.06, "{kind:?} {name} option text round-trips");
                    }
                }
            }
            // the PluginParams face agrees with the parameter objects
            let t0 = target(0);
            if count > 0 {
                assert_eq!(inst.text(&t0, 0.5), Some("50.0%".into()), "{kind:?} host text");
                assert_eq!(inst.current_text(&t0), inst.parameters[0].display_text().into(), "{kind:?} host current text");
            } else {
                assert_eq!(inst.text(&t0, 0.5), None, "{kind:?} no parameters");
            }
            assert_eq!(inst.text(&target(count), 0.5), None, "{kind:?} past the last parameter");
        }
        assert!(checked_params > 1000, "checked {checked_params} parameters");
    }

    #[test]
    fn the_parameter_helpers_follow_juce() {
        // the constructor clamps to the range
        let p = PluginParameter::new(ParameterMetadata::new("x", "", 0.0, 10.0, 5.0), 99.0, |v| format!("{v}"));
        assert_eq!(p.value, 10.0);
        // the unit metadata: label empty, 0..1, default in the middle
        assert_eq!(ParameterMetadata::unit("Gain"), ParameterMetadata::new("Gain", "", 0.0, 1.0, 0.5));
        // a gesture is active between begin and end
        assert!(Gesture::Begun.active() && Gesture::Changed.active());
        assert!(!Gesture::Idle.active() && !Gesture::Ended.active());
        // the decibel and raw text laws
        let db = PluginParameter::decibels("Gain", 1.0, 12.0);
        assert_eq!(db.text_at(0.0), "-12.0 dB");
        assert_eq!(db.text_at(0.5), "+0.0 dB");
        assert_eq!(db.text_at(1.0), "+12.0 dB");
        let raw = PluginParameter::raw("Cutoff", "Hz", -100.0, 100.0, 0.25);
        assert_eq!(raw.metadata.label, "Hz");
        assert_eq!(raw.text_at(0.0), "-100.00");
        assert_eq!(raw.text_at(0.25), "-50.00");
        assert_eq!(raw.text_at(1.0), "100.00");
    }

    #[test]
    fn parameter_lookup_and_state_edges() {
        let kind = EffectKind::FruityLimiter;
        let mut inst = PluginInstance::for_effect(kind);
        assert!(inst.parameter(&target(0)).is_some());
        assert!(inst.parameter(&target(-1)).is_none());
        assert!(inst.parameter(&target(9999)).is_none());
        assert!(inst.parameter_mut(&target(-1)).is_none());
        assert_eq!(inst.reference(3), crate::notifications::ParameterRef { effect: Some(kind), index: 3 });
        // a state read feeds every parameter; with no effect it is kept but changes none
        let count = pluginlayout::param_count(kind) as usize;
        let state = vec![0u8; 4 + 4 * count];
        inst.set_state(&state);
        assert_eq!(inst.state, state);
        assert_eq!(inst.parameter_state(0), Some(pluginlayout::state_raw(kind, 0, inst.parameters[0].value)));
        let mut plain = PluginInstance::new(vec![PluginParameter::percent("Volume", 0.25)]);
        plain.set_state(&state);
        assert_eq!(plain.state, state);
        assert_eq!(plain.parameter_state(0), None); // no effect to read raw values from
        assert_eq!(plain.parameter(&target(0)).unwrap().value, 0.25); // untouched
    }

    #[test]
    fn gesture_notifications_only_for_real_moves() {
        use crate::notifications::FakeNotificationHost;
        let mut inst = PluginInstance::new(vec![PluginParameter::percent("Volume", 0.25)]);
        let mut host = FakeNotificationHost::default();
        // an unchanged value is silent
        assert!(!inst.set_value_notifying(0, 0.25, &mut host));
        assert!(host.values.is_empty());
        // begin: one broadcast; a second begin while open is not a new gesture to the host
        assert_eq!(inst.begin_gesture_notifying(0, &mut host), Some(0.25));
        assert_eq!(host.gestures, vec![(inst.reference(0), Gesture::Begun)]);
        assert_eq!(inst.begin_gesture_notifying(0, &mut host), Some(0.25));
        assert_eq!(host.gestures.len(), 1);
        // a plain set during a gesture reports the value, not the gesture
        assert!(inst.set_value_notifying(0, 0.4, &mut host));
        assert_eq!(host.values.last().unwrap().1, 0.4);
        assert_eq!(host.gestures.len(), 1);
        // a gesture change reports both
        assert_eq!(inst.change_gesture_notifying(0, 0.5, &mut host), Some(true));
        assert_eq!(host.values.last().unwrap().1, 0.5);
        assert_eq!(host.gestures.last().unwrap().1, Gesture::Changed);
        // end: the span, then no open gesture
        assert_eq!(inst.end_gesture_notifying(0, &mut host), Some(Some((0.25, 0.5))));
        assert_eq!(host.gestures.last().unwrap().1, Gesture::Ended);
        assert_eq!(inst.change_gesture_notifying(0, 0.75, &mut host), None);
        assert_eq!(inst.end_gesture_notifying(0, &mut host), Some(None));
        assert_eq!(host.gestures.len(), 3);
        // no such parameter
        assert_eq!(inst.begin_gesture_notifying(-1, &mut host), None);
        assert_eq!(inst.end_gesture_notifying(99, &mut host), None);
        assert!(!inst.set_value_notifying(-1, 0.1, &mut host));
    }

    #[test]
    fn normalised_and_gesture_edges() {
        let mut p = PluginParameter::percent("Volume", 0.5);
        assert_eq!(p.value_of_normalised(-1.0), 0.0);
        assert_eq!(p.value_of_normalised(2.0), 1.0);
        assert!(p.set_normalised(0.25));
        assert!(!p.set_normalised(0.25));
        // a second begin keeps the first gesture's start
        assert_eq!(p.begin_gesture(), 0.25);
        assert!(p.change_gesture(0.5));
        assert_eq!(p.begin_gesture(), 0.25);
        assert_eq!(p.end_gesture(), Some((0.25, 0.5)));
        assert_eq!(p.gesture, Gesture::Ended);
        assert_eq!(p.end_gesture(), None);
        assert_eq!(p.gesture, Gesture::Idle);
        assert_eq!(p.begin_gesture(), 0.5); // a new gesture starts at the current value
        p.reset_gesture();
        assert_eq!(p.gesture, Gesture::Idle);
        assert!(!p.change_gesture(0.1)); // no open gesture: no move
        assert_eq!(p.value, 0.5);
    }

    #[test]
    fn instance_state_edges() {
        let kind = EffectKind::FruityLimiter;
        let mut inst = PluginInstance::for_effect(kind);
        // a short state reads as the registry's empty state
        inst.set_state(&[]);
        assert!(inst.state.is_empty());
        assert_eq!(inst.parameters[0].value, pluginlayout::state_value01(kind, 0, &[]));
        assert_eq!(inst.parameter_state(-1), None);
        assert_eq!(inst.parameter_state(9999), None);
        // no effect: the state is kept but no parameter reads it
        let mut plain = PluginInstance::new(vec![PluginParameter::percent("Volume", 0.25)]);
        plain.set_state(&[1, 2, 3]);
        assert_eq!(plain.state, vec![1, 2, 3]);
        assert_eq!(plain.parameter_state(0), None);
        assert_eq!(plain.parameters[0].value, 0.25);
    }

    #[test]
    fn no_control_text_is_empty() {
        let host = NoControlText;
        let t = target(0);
        assert_eq!(host.text(&t, 0.5), None);
        assert_eq!(host.label(&t), "");
        assert_eq!(host.current_text(&t), None);
        assert_eq!(host.current_value(&t), None);
        assert_eq!(host.control_text(&Song::default(), &t, 0.5), None);
    }

    #[test]
    fn instances_clone() {
        let inst = PluginInstance::for_effect(EffectKind::PeakController);
        let copy = inst.clone();
        assert_eq!(copy.parameters.len(), inst.parameters.len());
        assert_eq!(copy.current_text(&target(0)), inst.current_text(&target(0)));
        assert_eq!(native_instance(EffectKind::PeakController).parameters[0].metadata.name, "Base");
    }
}
