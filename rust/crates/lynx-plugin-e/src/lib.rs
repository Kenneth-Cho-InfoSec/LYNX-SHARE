//! Port of the remaining LYNX SHARE plugin sources: the ARA 2 document / region / archive bookkeeping of the host
//! (`src/engine/AraHost.cpp`) and the CLAP plugin extensions of `src/plugin/ClapEntry.cpp` that decide what a plugin
//! says about itself and how it saves / loads its state. See `PORTING.md`.
//!
//! Already ported elsewhere and not duplicated here:
//! - `src/core/AraLink.h` -> `lynx-core::song::{AraLink, AraDocumentArchive}`;
//! - `src/core/AraRegions.h` -> `lynx-plugin-c::ara_regions`;
//! - `src/plugin/ClapEntry.cpp`'s module entry / factory -> `lynx-plugin-c::clap_entry`, its descriptors / events /
//!   routing / transport -> `lynx-platform-b::clap_entry`;
//! - `src/plugin/{Vst3Entry,Lv2Entry}.cpp`, `ExportCatalog.h`, `ExportProcessor.cpp`, `LinkAnchor.cpp` and
//!   `lv2/JuceLV2Defines.h` -> `lynx-plugin-c` / `lynx-platform` / `lynx-platform-b`.

pub mod ara_documents;
pub mod ara_sdk;
pub mod clap_ext;
pub mod clap_gui;
pub mod rack_reuse;
