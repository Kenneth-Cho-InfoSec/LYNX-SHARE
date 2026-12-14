//! The Browser's search index, re-exported from `lynx-core-g::searchindex` (one port, not two).
//!
//! This crate used to vendor its own copy because `lynx-core-g`'s dependency chain did not compile.
//! That chain is green again, so the single implementation lives in `lynx-core-g`.

pub use lynx_core_g::searchindex::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    fn ok(s: &[u8]) -> bool {
        is_well_formed_utf8(s)
    }

    #[test]
    fn utf8_validation_matches_what_nsstring_accepts() {
        assert!(ok(b""));
        assert!(ok(b"kick.wav"));
        assert!(ok("Café.wav".as_bytes())); // precomposed é
        assert!(ok("Cafe\u{301}.wav".as_bytes())); // e + combining acute (NFD)
        assert!(ok("€ 808".as_bytes()));
        assert!(ok("🎹 keys".as_bytes())); // 4 bytes
        assert!(ok("\u{ffff}".as_bytes())); // U+FFFF, last 3-byte code point
        assert!(ok("\u{10ffff}".as_bytes())); // U+10FFFF, the last code point
        assert!(ok("\u{d7ff}".as_bytes())); // just below the surrogates
        assert!(!ok(b"\xff bad.wav")); // never valid in UTF-8
        assert!(!ok(b"caf\xe9.wav")); // Latin-1 é
        assert!(!ok(b"\xc0\xaf")); // overlong '/'
        assert!(!ok(b"\xc1\xbf"));
        assert!(!ok(b"\xe0\x80\xaf")); // overlong 3-byte
        assert!(!ok(b"\xf0\x80\x80\xaf")); // overlong 4-byte
        assert!(!ok(b"\xed\xa0\x80")); // U+D800 (a lone surrogate)
        assert!(!ok(b"\xed\xbf\xbf")); // U+DFFF
        assert!(!ok(b"\xf4\x90\x80\x80")); // past U+10FFFF
        assert!(!ok(b"\xf5\x80\x80\x80"));
        assert!(!ok(b"\xe2\x82")); // cut short
        assert!(!ok(b"\x80")); // a lone continuation byte
        assert!(!ok(b"ab\xc3")); // cut short at the end
        assert!(!ok(b"a\0b")); // NUL
    }

    #[test]
    fn is_under_respects_separators() {
        assert!(is_under("/a/b", "/a"));
        assert!(is_under("/a", "/a"));
        assert!(!is_under("/ab", "/a"));
        assert!(is_under("C:\\a", "C:\\"));
        assert!(!is_under("", "/a"));
        assert!(!is_under("/a", ""));
    }

    fn fake_fs(folders: Rc<RefCell<HashMap<String, FolderListing>>>) -> FileSystem {
        let times = folders.clone();
        let lists = folders.clone();
        FileSystem {
            folder_time: Some(Box::new(move |path: &str| times.borrow().get(path).map(|f| f.time).unwrap_or(-1))),
            list: Some(Box::new(move |path: &str| lists.borrow().get(path).cloned().unwrap_or_default())),
            separator: '/',
        }
    }

    #[test]
    fn refresh_finds_and_filters() {
        let mut data = HashMap::new();
        data.insert(
            "/music".to_string(),
            FolderListing {
                exists: true,
                time: 1,
                files: vec!["kick.wav".into(), "note.txt".into()],
                subfolders: vec!["hats".into()],
            },
        );
        data.insert(
            "/music/hats".to_string(),
            FolderListing { exists: true, time: 2, files: vec!["open hat.wav".into()], subfolders: vec![] },
        );
        let data = Rc::new(RefCell::new(data));
        let fs = fake_fs(data.clone());
        let mut index = Index::default();
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 2);
        assert_eq!(index.folder_count(), 2);
        assert_eq!(index.file_count(), 3);

        let roots = vec!["/music".to_string()];
        let (found, truncated) = index.find("wav", &roots, 10);
        assert_eq!(found, vec!["/music/kick.wav", "/music/hats/open hat.wav"]);
        assert!(!truncated);
        let (found, truncated) = index.find("wav", &roots, 1);
        assert_eq!(found.len(), 1);
        assert!(truncated);

        // a cached walk: nothing dirty, nothing listed again
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 0);

        // a file gone from a listed folder: dirty, and the folder's listing replaces the old one
        data.borrow_mut().get_mut("/music").unwrap().files = vec!["snare.wav".into()];
        data.borrow_mut().get_mut("/music").unwrap().time = 3;
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 1);
        assert_eq!(index.find("kick", &roots, 10).0, Vec::<String>::new());

        // folder matches: /music holds a wav below it, /music/hats directly
        let matches = index.folder_matches(&|name: &str| name.ends_with(".wav"));
        assert_eq!(matches.of("/music"), Contents::Some);
        assert_eq!(matches.of("/music/hats"), Contents::Some);
        index.mark_complete("/music");
        let matches = index.folder_matches(&|name: &str| name.ends_with(".wav"));
        assert_eq!(matches.of("/music"), Contents::Some);
    }

    #[test]
    fn text_round_trip_and_sweep() {
        let mut data = HashMap::new();
        data.insert(
            "/a".to_string(),
            FolderListing { exists: true, time: 7, files: vec!["x.wav".into()], subfolders: vec!["b".into()] },
        );
        data.insert(
            "/a/b".to_string(),
            FolderListing { exists: true, time: 8, files: vec![], subfolders: vec![] },
        );
        let fs = fake_fs(Rc::new(RefCell::new(data)));
        let mut index = Index::default();
        assert_eq!(index.refresh("/a", &fs, None, None, 0), 2);
        index.mark_complete("/a");
        let text = index.to_text();
        let mut back = Index::default();
        assert!(back.from_text(&text));
        assert_eq!(back.to_text(), text);
        assert!(back.is_complete("/a/b"));
        assert!(!Index::default().from_text("nope"));

        let mark = back.begin_rebuild();
        back.sweep(mark);
        assert_eq!(back.folder_count(), 0);
        assert!(!back.is_complete("/a"));
    }
}
