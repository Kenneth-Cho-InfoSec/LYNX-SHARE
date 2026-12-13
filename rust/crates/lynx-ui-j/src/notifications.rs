//! The host side of a parameter's notifications: listeners, and the value / gesture broadcasts. The app's JUCE
//! `AudioProcessorListener` / `AudioProcessorParameter::Listener` implementation fits behind [`NotificationHost`];
//! [`PluginInstance`](crate::plugin_params::PluginInstance) calls it on every edit.

use lynx_core::song::mixer::EffectKind;

use crate::plugin_params::Gesture;

/// Which parameter a notification is about: the effect (none for a plain plugin) and its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParameterRef {
    pub effect: Option<EffectKind>,
    pub index: i32,
}

/// A listener of parameter changes (JUCE's `AudioProcessorParameter::Listener`).
pub trait ParameterListener {
    fn value_changed(&mut self, parameter: ParameterRef, value: f32);
    fn gesture_changed(&mut self, _parameter: ParameterRef, _gesture: Gesture) {}
}

/// The host's notification state: who listens, and the broadcasts.
pub trait NotificationHost {
    fn add_listener(&mut self, listener: Box<dyn ParameterListener>) -> usize;
    fn remove_listener(&mut self, id: usize) -> bool;
    fn notify_value_changed(&mut self, parameter: ParameterRef, value: f32);
    fn notify_gesture(&mut self, parameter: ParameterRef, gesture: Gesture);
}

/// A test / embedding host: keeps its listeners and records what was broadcast.
#[derive(Default)]
pub struct FakeNotificationHost {
    next_id: usize,
    listeners: Vec<(usize, Box<dyn ParameterListener>)>,
    pub values: Vec<(ParameterRef, f32)>,
    pub gestures: Vec<(ParameterRef, Gesture)>,
}

impl FakeNotificationHost {
    pub fn listener_count(&self) -> usize {
        self.listeners.len()
    }
}

impl NotificationHost for FakeNotificationHost {
    fn add_listener(&mut self, listener: Box<dyn ParameterListener>) -> usize {
        self.next_id += 1;
        self.listeners.push((self.next_id, listener));
        self.next_id
    }

    fn remove_listener(&mut self, id: usize) -> bool {
        let before = self.listeners.len();
        self.listeners.retain(|(i, _)| *i != id);
        self.listeners.len() != before
    }

    fn notify_value_changed(&mut self, parameter: ParameterRef, value: f32) {
        self.values.push((parameter, value));
        for (_, l) in &mut self.listeners {
            l.value_changed(parameter, value);
        }
    }

    fn notify_gesture(&mut self, parameter: ParameterRef, gesture: Gesture) {
        self.gestures.push((parameter, gesture));
        for (_, l) in &mut self.listeners {
            l.gesture_changed(parameter, gesture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_params::PluginInstance;
    use std::sync::{Arc, Mutex};

    struct Log(Arc<Mutex<Vec<String>>>);

    impl ParameterListener for Log {
        fn value_changed(&mut self, parameter: ParameterRef, value: f32) {
            self.0.lock().unwrap().push(format!("value {} {value}", parameter.index));
        }
        fn gesture_changed(&mut self, parameter: ParameterRef, gesture: Gesture) {
            self.0.lock().unwrap().push(format!("gesture {} {gesture:?}", parameter.index));
        }
    }

    #[test]
    fn listeners_hear_values_and_gestures() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut host = FakeNotificationHost::default();
        let id = host.add_listener(Box::new(Log(log.clone())));
        assert_eq!(host.listener_count(), 1);

        let mut inst = PluginInstance::for_effect(EffectKind::FruityLimiter);
        let start = inst.begin_gesture_notifying(0, &mut host).unwrap();
        assert!(inst.change_gesture_notifying(0, 0.7, &mut host).unwrap());
        assert_eq!(inst.end_gesture_notifying(0, &mut host).unwrap(), Some((start, 0.7)));

        let reference = inst.reference(0);
        assert_eq!(host.gestures, vec![(reference, Gesture::Begun), (reference, Gesture::Changed), (reference, Gesture::Ended)]);
        assert_eq!(host.values, vec![(reference, 0.7)]);
        assert_eq!(*log.lock().unwrap(), vec!["gesture 0 Begun", "value 0 0.7", "gesture 0 Changed", "gesture 0 Ended"]);

        // a plain value set broadcasts the value only
        assert!(inst.set_value_notifying(1, 0.2, &mut host));
        assert_eq!(host.values.len(), 2);
        assert_eq!(host.gestures.len(), 3);
        assert_eq!(log.lock().unwrap().len(), 5); // …and the listener heard that value too
        // no such parameter
        assert!(!inst.set_value_notifying(999, 0.1, &mut host));
        assert_eq!(inst.change_gesture_notifying(0, 0.1, &mut host), None); // no open gesture

        assert!(host.remove_listener(id));
        assert!(!host.remove_listener(id));
        assert!(inst.set_value_notifying(1, 0.3, &mut host));
        assert_eq!(log.lock().unwrap().len(), 5); // the removed listener heard nothing
    }

    #[test]
    fn fan_out_reaches_every_listener_in_order_until_removed() {
        struct Tag(&'static str, Arc<Mutex<Vec<String>>>);
        impl ParameterListener for Tag {
            fn value_changed(&mut self, parameter: ParameterRef, value: f32) {
                self.1.lock().unwrap().push(format!("{} value {} {value}", self.0, parameter.index));
            }
            fn gesture_changed(&mut self, parameter: ParameterRef, gesture: Gesture) {
                self.1.lock().unwrap().push(format!("{} gesture {} {gesture:?}", self.0, parameter.index));
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut host = FakeNotificationHost::default();
        let a = host.add_listener(Box::new(Tag("a", log.clone())));
        let b = host.add_listener(Box::new(Tag("b", log.clone())));
        assert!(b > a);
        assert_eq!(host.listener_count(), 2);

        let mut inst = PluginInstance::new(vec![crate::plugin_params::PluginParameter::percent("Vol", 0.5)]);
        // a second begin while a gesture is open is not broadcast again, and neither is an end without one
        inst.begin_gesture_notifying(0, &mut host).unwrap();
        inst.begin_gesture_notifying(0, &mut host).unwrap();
        assert_eq!(host.gestures.len(), 1);
        // changing to the same value is silent; a clamped change broadcasts the clamped value
        assert_eq!(inst.change_gesture_notifying(0, 0.5, &mut host), Some(false));
        assert!(host.values.is_empty());
        assert!(inst.change_gesture_notifying(0, 2.0, &mut host).unwrap());
        assert_eq!(host.values[0].1, 1.0);
        // a plain set during the gesture reports the value and the gesture's change
        assert!(inst.set_value_notifying(0, 0.25, &mut host));
        assert_eq!(host.gestures.len(), 2);
        inst.end_gesture_notifying(0, &mut host).unwrap();
        assert_eq!(inst.end_gesture_notifying(0, &mut host), Some(None));
        assert_eq!(host.gestures.len(), 3); // the second end broadcast nothing
        assert_eq!(
            *log.lock().unwrap(),
            [
                "a gesture 0 Begun", "b gesture 0 Begun",
                "a value 0 1", "b value 0 1",
                "a gesture 0 Changed", "b gesture 0 Changed",
                "a value 0 0.25", "b value 0 0.25",
                "a gesture 0 Changed", "b gesture 0 Changed",
                "a gesture 0 Ended", "b gesture 0 Ended",
            ]
        );

        // removing the first listener leaves the second subscribed; ids are never reused
        assert!(host.remove_listener(a));
        let c = host.add_listener(Box::new(Tag("c", log.clone())));
        assert!(c > b);
        log.lock().unwrap().clear();
        assert!(inst.set_value_notifying(0, 0.75, &mut host));
        assert_eq!(*log.lock().unwrap(), ["b value 0 0.75", "c value 0 0.75"]);
    }
}
