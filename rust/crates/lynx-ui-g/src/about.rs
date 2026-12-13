//! The About window's model. Port of `MainComponent::makeAboutWindow` in `src/ui/MainComponent.cpp`
//! (the window itself is host glue).

pub const WIDTH: i32 = 432;
pub const LOGO_SIZE: i32 = 128;
pub const VERSION_HEIGHT: i32 = 24;
pub const DIALOG_PADDING: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AboutFont {
    Body,
    Small,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutBlock {
    /// the paragraphs, one line each in the C++ (a paragraph may wrap)
    pub paragraphs: Vec<String>,
    pub font: AboutFont,
    /// a secondary (quiet) colour
    pub quiet: bool,
    /// the gap after the block in the layout
    pub gap_after: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutButton {
    pub text: String,
    pub result: i32,
    pub primary: bool,
    pub component_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutModel {
    pub title: String,
    pub version_text: String,
    pub version_component_id: String,
    /// the logo, then the text blocks
    pub blocks: Vec<AboutBlock>,
    pub buttons: Vec<AboutButton>,
}

/// The About window of this version.
pub fn about_model(app_version: &str) -> AboutModel {
    AboutModel {
        title: "LYNX SHARE".into(),
        version_text: format!("Version {app_version}"),
        version_component_id: "about.version".into(),
        blocks: vec![
            AboutBlock {
                paragraphs: vec![
                    "Lightweight C++/JUCE DAW: FL Studio-style patterns and Ableton Live-style clips.\nIndependent implementation: no Image-Line or Ableton code was copied."
                        .into(),
                    "Opens .flp, .als, .flm, .dawproject, .band, .blx and .mmp projects, tracker modules and MIDI, and DirectWave, SoundFont, .gig and unprotected Kontakt instruments; exports .flp, .als, .flm, .dawproject and MIDI."
                        .into(),
                    "Samples: WAV, AIFF, FLAC, OGG, MP3, WavPack, Kontakt .ncw and M4A / AAC (on Linux with ffmpeg).".into(),
                ],
                font: AboutFont::Body,
                quiet: false,
                gap_after: 10,
            },
            AboutBlock {
                paragraphs: vec![
                    "Logo by w3teal\nAbleton Link by Ableton AG (GPL 2.0 or later). Every open-source component and its licence: THIRD_PARTY.md"
                        .into(),
                ],
                font: AboutFont::Small,
                quiet: true,
                gap_after: 14,
            },
            AboutBlock {
                paragraphs: vec!["LYNX SHARE is free and open source. Donations are optional and help it keep going.".into()],
                font: AboutFont::Body,
                quiet: true,
                gap_after: 0,
            },
        ],
        buttons: vec![
            AboutButton { text: "Support LYNX SHARE".into(), result: 2, primary: false, component_id: "about.support".into() },
            AboutButton { text: "OK".into(), result: 1, primary: true, component_id: String::new() },
        ],
    }
}

/// What the host measures: the wrapped height of each paragraph.
pub trait AboutHost {
    fn paragraph_height(&self, paragraph: &str, width: i32, font: AboutFont) -> i32;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutLayout {
    /// the dialog's width, the content's plus its padding
    pub dialog_width: i32,
    pub content_width: i32,
    pub version: Rect,
    pub logo: Rect,
    /// each block's lines and height
    pub blocks: Vec<BlockLayout>,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockLayout {
    pub line_heights: Vec<i32>,
    pub y: i32,
    pub height: i32,
}

pub fn about_layout(host: &impl AboutHost, model: &AboutModel) -> AboutLayout {
    let mut y = VERSION_HEIGHT + 14;
    let version = Rect { x: 0, y: 0, w: WIDTH, h: VERSION_HEIGHT };
    let logo = Rect { x: (WIDTH - LOGO_SIZE) / 2, y, w: LOGO_SIZE, h: LOGO_SIZE };
    y += LOGO_SIZE + 14;
    let mut blocks = Vec::new();
    for b in &model.blocks {
        let mut line_heights = Vec::new();
        for p in &b.paragraphs {
            for line in p.split('\n') {
                line_heights.push(host.paragraph_height(line, WIDTH, b.font));
            }
        }
        let start = y;
        let height: i32 = line_heights.iter().map(|h| h + 2).sum();
        y += height + b.gap_after;
        blocks.push(BlockLayout { line_heights, y: start, height });
    }
    AboutLayout {
        dialog_width: WIDTH + 2 * DIALOG_PADDING,
        content_width: WIDTH,
        version,
        logo,
        blocks,
        height: y,
    }
}

/// The text a copy action takes: the version line, or the whole window's text.
pub fn copy_version(model: &AboutModel) -> &str {
    &model.version_text
}

pub fn copy_text(model: &AboutModel) -> String {
    let mut out = format!("{}\n{}\n", model.title, model.version_text);
    for b in &model.blocks {
        for p in &b.paragraphs {
            out.push_str(p);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Measure;

    impl AboutHost for Measure {
        fn paragraph_height(&self, paragraph: &str, _width: i32, _font: AboutFont) -> i32 {
            // 16 px a line for the body, 12 for the small text, wrapped every 40 characters
            16 * ((paragraph.chars().count() as i32 + 39) / 40).max(1)
        }
    }

    #[test]
    fn the_about_model_names_the_version_and_the_credits() {
        let m = about_model("0.1.34");
        assert_eq!(m.title, "LYNX SHARE");
        assert_eq!(m.version_text, "Version 0.1.34");
        assert_eq!(m.version_component_id, "about.version");
        assert_eq!(m.blocks.len(), 3);
        assert_eq!(m.blocks[0].font, AboutFont::Body);
        assert!(!m.blocks[0].quiet);
        assert_eq!(m.blocks[1].font, AboutFont::Small);
        assert!(m.blocks[1].quiet);
        assert_eq!(m.blocks[2].gap_after, 0);
        assert!(m.blocks[0].paragraphs[1].contains(".flp"));
        assert!(m.blocks[0].paragraphs[1].contains(".dawproject"));
        assert!(m.blocks[0].paragraphs[2].contains("M4A / AAC"));
        assert!(m.blocks[1].paragraphs[0].contains("Logo by w3teal"));
        assert!(m.blocks[1].paragraphs[0].contains("Ableton Link by Ableton AG"));
        assert!(m.blocks[1].paragraphs[0].contains("THIRD_PARTY.md"));
        assert!(m.blocks[2].paragraphs[0].contains("free and open source"));
        // OK is the accent default; Support is secondary
        assert_eq!(m.buttons.len(), 2);
        assert_eq!(m.buttons[0].result, 2);
        assert!(!m.buttons[0].primary);
        assert_eq!(m.buttons[0].component_id, "about.support");
        assert_eq!(m.buttons[1].result, 1);
        assert!(m.buttons[1].primary);
    }

    #[test]
    fn the_layout_stacks_the_version_logo_and_blocks() {
        let m = about_model("0.1.34");
        let l = about_layout(&Measure, &m);
        assert_eq!(l.dialog_width, WIDTH + 48);
        assert_eq!(l.content_width, WIDTH);
        assert_eq!(l.version, Rect { x: 0, y: 0, w: WIDTH, h: VERSION_HEIGHT });
        assert_eq!(l.logo.x, (WIDTH - LOGO_SIZE) / 2);
        assert_eq!(l.logo.y, VERSION_HEIGHT + 14);
        assert_eq!(l.blocks[0].y, VERSION_HEIGHT + 14 + LOGO_SIZE + 14);
        // no gap after the last block
        let last = l.blocks.last().unwrap();
        assert_eq!(l.height, last.y + last.height);
        // a paragraph with a newline is two lines
        assert_eq!(l.blocks[0].line_heights.len(), 4);
    }

    #[test]
    fn copying_takes_the_version_or_the_whole_text() {
        let m = about_model("0.1.34");
        assert_eq!(copy_version(&m), "Version 0.1.34");
        let text = copy_text(&m);
        assert!(text.starts_with("LYNX SHARE\nVersion 0.1.34\n"));
        assert!(text.contains("Logo by w3teal"));
        assert!(text.ends_with('\n'));
    }
}
