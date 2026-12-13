//! The effect-state registry: every `EffectKind`'s state controls with their
//! ranges and defaults, and a value reader for both raw state bytes and raw
//! integer values.
//!
//! The seven effects whose C++ has state-backed editor controls (Maximus,
//! Fruity Delay Bank, Multiband Delay, EQUO, Convolver, Vocodex, Love Philter)
//! carry their real tables and byte readers (see `pluginlayout_state`). Every
//! other kind has no state parameters in `core/StateParams.cpp`, so its table
//! is empty and every lookup returns 0: that is the identity default, not a
//! placeholder.

use lynx_core::song::mixer::EffectKind;

pub use crate::pluginlayout::StateParam;

/// The state controls of `kind`, in the C++ table order (empty = none).
pub fn state_params(kind: EffectKind) -> &'static [StateParam] {
    crate::pluginlayout::state_table(kind)
}

/// The default raw value of every state control (empty = none).
pub fn state_default(kind: EffectKind) -> Vec<i32> {
    state_params(kind).iter().map(|param| param.default).collect()
}

/// What `state_value01` can read: FL's raw state bytes, or already-decoded
/// raw integer values.
pub trait RawState {
    fn value01(self, kind: EffectKind, index: i32) -> f32;
}

impl RawState for &[i32] {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        if index < 0 {
            return 0.0;
        }
        let Some(param) = state_params(kind).get(index as usize) else {
            return 0.0;
        };
        let raw = self
            .get(index as usize)
            .copied()
            .unwrap_or(param.default)
            .clamp(param.minimum, param.maximum);
        if param.maximum > param.minimum {
            (raw - param.minimum) as f32 / (param.maximum - param.minimum) as f32
        } else {
            0.0
        }
    }
}

impl RawState for &Vec<i32> {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        self.as_slice().value01(kind, index)
    }
}

impl<const N: usize> RawState for &[i32; N] {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        self.as_slice().value01(kind, index)
    }
}

impl RawState for &[u8] {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        let table = state_params(kind);
        if index < 0 || index as usize >= table.len() {
            return 0.0;
        }
        let plain = crate::pluginlayout::param_count(kind) - table.len() as i32;
        crate::pluginlayout::state_value01(kind, plain + index, self)
    }
}

impl RawState for &Vec<u8> {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        self.as_slice().value01(kind, index)
    }
}

impl<const N: usize> RawState for &[u8; N] {
    fn value01(self, kind: EffectKind, index: i32) -> f32 {
        self.as_slice().value01(kind, index)
    }
}

/// A state control's 0…1 value: `raw` is FL's state bytes (`&[u8]`) or the
/// control's raw integer values (`&[i32]`), `index` is the control's position
/// in `state_params(kind)`.
pub fn state_value01<R: RawState>(kind: EffectKind, raw: R, index: i32) -> f32 {
    raw.value01(kind, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_values_use_the_table_range() {
        let kind = EffectKind::FruityDelayBank;
        let table = state_params(kind);
        assert!(!table.is_empty());
        let param = table[0];
        assert_eq!(state_value01(kind, &[param.minimum], 0), 0.0);
        assert_eq!(state_value01(kind, &[param.maximum], 0), 1.0);
        assert!((state_value01(kind, &[param.default], 0) - (param.default - param.minimum) as f32 / (param.maximum - param.minimum) as f32).abs() < 1e-6);
        assert_eq!(state_value01(kind, &[param.maximum], 9999), 0.0);
        assert_eq!(state_value01(kind, &[param.maximum], -1), 0.0);
    }

    #[test]
    fn kinds_without_state_have_an_empty_identity_table() {
        assert!(state_params(EffectKind::Eq).is_empty());
        assert!(state_default(EffectKind::Eq).is_empty());
        assert_eq!(state_value01(EffectKind::Eq, &[] as &[u8], 0), 0.0);
        assert_eq!(state_value01(EffectKind::Eq, &[0i32] as &[i32], 0), 0.0);
    }
}
