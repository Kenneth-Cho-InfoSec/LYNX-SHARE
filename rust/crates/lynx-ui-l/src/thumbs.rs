//! Port of the JUCE-free logic of `src/ui/PluginThumbs.{h,cpp}`: FL's picture budget, the cache
//! file name of a plugin key and the shrink size. Drawing, capturing and the background process
//! are host glue.

/// FL's picture budget: half the editor, at most 258 × 128.
pub const PICTURE_SCALE: f32 = 0.5;
pub const MAX_WIDTH: i32 = 258;
pub const MAX_HEIGHT: i32 = 128;

/// `key` → a picture file name: a slug of the key plus an FNV-1a hash of the whole key, so two
/// plugins whose names fold to the same slug still differ. "lynx:fx:Facet EQ" → "fx-facet-eq-ecf78b01.png".
pub fn file_name_for(key: &str) -> String {
    let mut text = key.to_owned();
    for (prefix, short) in [("lynx:gen:", "gen-"), ("lynx:fx:", "fx-")] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = format!("{short}{rest}");
            break;
        }
    }
    let mut slug: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ' ')
        .collect();
    slug = slug.replace(' ', "-");
    slug.truncate(48);

    // FNV-1a of the whole key, over its bytes
    let mut h: u32 = 2166136261;
    for b in key.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    format!("{slug}-{h:08x}.png")
}

/// The size a picture is kept at: `pictureScale` (per display pixel) and FL's budget, never enlarged.
pub fn shrink_size(width: i32, height: i32, pixels_per_unit: f32) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return (0, 0);
    }
    let scale = (PICTURE_SCALE as f64 / pixels_per_unit.max(0.01) as f64)
        .min(MAX_WIDTH as f64 / width as f64)
        .min(MAX_HEIGHT as f64 / height as f64);
    if scale >= 1.0 {
        return (width, height);
    }
    (
        ((width as f64 * scale).round() as i32).max(1),
        ((height as f64 * scale).round() as i32).max(1),
    )
}

/// How many halvings happen before the last resize (a box filter keeps fine lines).
pub fn halvings(width: i32, height: i32, target_width: i32, target_height: i32) -> u32 {
    let (mut w, mut h, mut n) = (width, height, 0);
    while w >= target_width * 2 && h >= target_height * 2 {
        w /= 2;
        h /= 2;
        n += 1;
    }
    n
}

/// The version folder of LYNX's own pictures ("1.0.34-r5"): the version's digits, letters and dots,
/// then the drawing rule's revision.
pub fn native_folder_name(version: &str) -> String {
    let kept: String = version
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || c.is_ascii_lowercase())
        .collect();
    format!("{kept}-r5")
}

/// The picture of `key` in `folder` (it may not exist yet).
pub fn file_for(folder: &str, key: &str) -> String {
    let folder = folder.trim_end_matches(['/', '\\']);
    if folder.is_empty() {
        return file_name_for(key);
    }
    format!("{folder}/{}", file_name_for(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_slugs_plus_a_hash() {
        assert_eq!(file_name_for("lynx:fx:Facet EQ"), "fx-facet-eq-ecf78b01.png");
        assert_eq!(file_name_for("lynx:gen:Sakura"), "gen-sakura-a1ea2057.png");
        // the hash of the whole key keeps same-slug keys apart
        assert_ne!(file_name_for("a b"), file_name_for("A B"));
        assert!(file_name_for("a b").starts_with("a-b-"));
        // long names are cut to 48 characters of slug
        let long = file_name_for(&"x".repeat(100));
        assert_eq!(long.len(), 48 + 1 + 8 + 4);
        // the extension is stripped from the slug characters ('.' is not kept)
        assert!(file_name_for("VST3-Surge XT-1a2b3c4d").starts_with("vst3-surge-xt-1a2b3c4d-"));
    }

    #[test]
    fn pictures_shrink_to_the_budget() {
        assert_eq!(shrink_size(1000, 400, 1.0), (258, 103));
        assert_eq!(shrink_size(100, 50, 1.0), (50, 25));
        assert_eq!(shrink_size(100, 50, 2.0), (25, 13));
        assert_eq!(shrink_size(100, 50, 0.5), (100, 50)); // never enlarged
        assert_eq!(shrink_size(0, 50, 1.0), (0, 0));
        assert_eq!(shrink_size(1000, 400, 0.0), shrink_size(1000, 400, 0.01));
    }

    #[test]
    fn halving_stops_near_the_target() {
        assert_eq!(halvings(1000, 400, 258, 103), 1);
        assert_eq!(halvings(800, 400, 100, 50), 3);
        assert_eq!(halvings(100, 50, 100, 50), 0);
    }

    #[test]
    fn files_live_in_the_version_folder() {
        assert_eq!(native_folder_name("1.0.34"), "1.0.34-r5");
        assert_eq!(native_folder_name("1.0.34 beta"), "1.0.34beta-r5"); // only the kept characters
        assert_eq!(native_folder_name("1.0.34-BETA"), "1.0.34--r5"); // upper case is dropped
        assert_eq!(
            file_for("/tmp/thumbs/", "lynx:fx:Facet EQ"),
            "/tmp/thumbs/fx-facet-eq-ecf78b01.png"
        );
        assert_eq!(file_for("", "a"), file_name_for("a"));
    }
}
