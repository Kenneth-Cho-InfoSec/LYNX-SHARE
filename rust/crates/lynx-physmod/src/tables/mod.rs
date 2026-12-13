//! The compiled-in LPM parameter tables, one module per instrument (the C++ `tables/*.inc`).

pub mod marimba;
pub mod vibraphone;
pub mod xylophone;
pub mod glockenspiel;
pub mod tubularbells;
pub mod kalimba;

/// The six tables in model order (`lm::Model`).
pub static BUILT_IN: [&[u8]; 6] = [
    &marimba::LPM_MARIMBA,
    &vibraphone::LPM_VIBRAPHONE,
    &xylophone::LPM_XYLOPHONE,
    &glockenspiel::LPM_GLOCKENSPIEL,
    &tubularbells::LPM_TUBULARBELLS,
    &kalimba::LPM_KALIMBA,
];
