//! Port of the LYNX SHARE C++ UI components owned by this crate. See ../PORTING.md.
//!
//! Owned C++ sources: `src/ui/Tempo*`, `Toolbar*`, `TimerWhileShowing.h`, the meter / clock display files
//! (`WideMeterPaint.h`, `DynamicsDisplays.*`, `DesignDisplays.inc`), and the pure transport / editing helpers
//! they use (`core/TransportEdit.h`, `core/LiveScaleControl.h`). The JUCE widgets, windows and the final
//! `juce::Graphics` calls stay in the host.

pub mod dynamics_displays;
pub mod livehistory;
pub mod livescale;
pub mod output_monitor;
pub mod performance_meter;
pub mod tempo_detect;
pub mod tempo_dialog;
pub mod tempo_tapper_panel;
pub mod time_display;
pub mod timer_while_showing;
pub mod toolbar_edit;
pub mod toolbar_gestures;
pub mod toolbar_layout;
pub mod toolbar_misc;
pub mod toolbar_overflow;
pub mod transport_edit;
