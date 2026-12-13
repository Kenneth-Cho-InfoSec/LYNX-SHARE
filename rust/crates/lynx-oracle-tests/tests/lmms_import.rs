//! Translation of the container and error checks of `tests/Lmms190txTests.inc`
//! (`lmms190tx_container_and_errors`), against `project_xml` / `import_lmms`.
//! Skipped: the file-name helpers (`isLmmsFileName`, extensions) and `lmmsCreatorVersion`, which are not in
//! the Rust API, and the C++ preset rejection (the Rust importer has no matching check yet). The other C++
//! cases in that file check engine-side mixer/channel fields that the model boundary does not expose.

use std::collections::BTreeMap;

use lynx_formats::inflate::zlib_stored;
use lynx_formats::lmms_import::{import_lmms, project_xml, LmmsImportOptions};

const HEAD: &str = r#"bpm="120" mastervol="100" masterpitch="0" timesig_numerator="4" timesig_denominator="4""#;

fn project(tracks: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<!DOCTYPE lmms-project>
<lmms-project version="1.0" creator="LMMS" creatorversion="1.2.2" type="song"><head {HEAD}/><song><trackcontainer type="song">{tracks}</trackcontainer><fxmixer><fxchannel num="0" name="Master" volume="1"/></fxmixer></song></lmms-project>
"#
    )
}

fn instrument_track(name: &str, clips: &str) -> String {
    format!(
        r#"<track type="0" name="{name}" muted="0" solo="0"><instrumenttrack vol="100" pan="0" fxch="0" basenote="57" pitch="0" usemasterpitch="1"><instrument name="tripleoscillator"><tripleoscillator vol0="50" vol1="25" vol2="25" pan0="0" pan1="0" pan2="-100" coarse0="0" coarse1="-12" coarse2="12" finel0="0" finer0="10" finel1="0" finer1="0" finel2="0" finer2="0" stphdetun0="90" stphdetun1="0" stphdetun2="0" wavetype0="2" wavetype1="3" wavetype2="0" modalgo1="2" modalgo2="2" /></instrument><eldata fres="0.5" ftype="0" fcut="14000" fwet="0"><elvol pdel="0" att="0" hold="0.5" dec="0.5" sustain="0.5" rel="0.1" amt="0"/><elcut amt="0"/><elres amt="0"/></eldata><fxchain enabled="0" numofeffects="0"/></instrumenttrack>{clips}</track>"#
    )
}

fn mmpz(xml: &str) -> Vec<u8> {
    let mut out = (xml.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&zlib_stored(xml.as_bytes()));
    out
}

fn options() -> LmmsImportOptions {
    LmmsImportOptions { folder: "/proj".into(), files: BTreeMap::new() }
}

#[test]
fn lmms190tx_container_and_errors() {
    let text = project(&instrument_track(
        "Lead",
        r#"<pattern pos="0" len="192" muted="0"><note pos="0" len="48" key="57" vol="100" pan="0"/></pattern>"#,
    ));
    let z = mmpz(&text);
    let plain = project_xml(text.as_bytes()).expect("plain XML");
    let packed = project_xml(&z).expect("packed project");
    assert_eq!(plain, packed);

    let a = import_lmms(text.as_bytes(), &options()).expect("plain import");
    let b = import_lmms(&z, &options()).expect("packed import");
    assert_eq!(a.0.channels.len(), b.0.channels.len());
    assert_eq!(a.0.patterns.len(), b.0.patterns.len());
    assert_eq!(a.2.creator_version, "1.2.2");
    assert_eq!(a.2.file_version, 0);

    // not a project, damaged
    assert!(import_lmms(b"hello world, not xml", &options()).is_err());
    let mut broken = z.clone();
    broken.truncate(broken.len() / 2);
    broken[6] ^= 0x55;
    assert!(import_lmms(&broken, &options()).is_err());
    assert!(project_xml(b"not xml").is_err());
}
