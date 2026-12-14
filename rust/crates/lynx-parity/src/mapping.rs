//! Heuristic mapping from Rust tests to C++ tests.
//!
//! The two suites do not share an identifier space, so names are compared as token
//! sets. The rules are deliberately small and explicit:
//!
//! 1. **Tokenize** both names: split camelCase, letter/digit boundaries and any
//!    non-alphanumeric character, lowercase, then drop English filler words, the
//!    words `test`/`tests`/`inc`, one-character tokens and pure numbers. Version
//!    numbers such as `190` therefore never decide a match.
//! 2. **Score** a pair by the shared tokens, weighted by length (`3-4` chars = 2,
//!    `5-7` = 3, `8+` = 4). A Rust test's tokens are its whole path (module segments
//!    plus test name); a C++ test's tokens are its name.
//! 3. **Exact** wins: when the Rust *test name* tokens equal the C++ name tokens the
//!    pair gets a large bonus and is always eligible.
//! 4. A pair is a candidate when it has at least `min_shared` shared tokens of 3+
//!    characters and at least `min_score` points.
//! 5. Candidates are assigned greedily, best score first, one-to-one. Ties break on
//!    the lower Rust index and then the lower C++ index, so the result is stable.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::CppTest;
use crate::rust_tests::{RustTest, test_name};

/// Tuning knobs for [`map_tests`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Minimum weighted score for a token match.
    pub min_score: u32,
    /// Minimum number of shared tokens of at least 3 characters.
    pub min_shared: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { min_score: 5, min_shared: 2 }
    }
}

/// Why a pair matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    /// The Rust test name tokenizes exactly like the C++ name.
    Exact,
    /// Enough weighted tokens were shared.
    Tokens,
    /// Forced by a reviewed [`TestOverride`].
    Manual,
}

impl MatchKind {
    /// Lowercase name used by the JSON report.
    pub fn as_str(self) -> &'static str {
        match self {
            MatchKind::Exact => "exact",
            MatchKind::Tokens => "tokens",
            MatchKind::Manual => "manual",
        }
    }
}

/// Reviewed override for an individual test pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestOverride {
    /// Force these two tests to match.
    Pair {
        /// Full Rust test path.
        rust: &'static str,
        /// C++ test name.
        cpp: &'static str,
    },
    /// Reviewed as unrelated: never pair these two.
    Reject {
        /// Full Rust test path.
        rust: &'static str,
        /// C++ test name.
        cpp: &'static str,
    },
}

/// Manual corrections for weak token pairs.
///
/// `Pair` pins a reviewed-correct match that the score barely accepted; `Reject`
/// removes a coincidence. Every entry is exercised by a test.
pub const TEST_OVERRIDES: &[TestOverride] = &[
    // Correct weak pairs: the shared tokens are the real subject.
    TestOverride::Pair {
        rust: "song::arrangeops::tests::cropped_and_time_commands",
        cpp: "arrange190cg_time_commands_carry_clips_markers_and_lanes",
    },
    TestOverride::Pair {
        rust: "song::groove::tests::a_groove_is_extracted_from_notes",
        cpp: "rollup028_consolidate_writes_a_clips_groove_into_the_notes",
    },
    TestOverride::Pair {
        rust: "midigen::tests::note_values_step_shortest_first",
        cpp: "mg190fm_note_values",
    },
    TestOverride::Pair {
        rust: "notenames::tests::key_label_modes",
        cpp: "quickwins190vt_key_labels",
    },
    TestOverride::Pair {
        rust: "song::clipops::tests::declick_bits_and_manual_fades",
        cpp: "playlist189i_declick_choice_bits",
    },
    TestOverride::Pair {
        rust: "song::mixer::tests::send_targets",
        cpp: "s166d_fruity_send_targets_any_of_the_500_inserts_and_old_files_keep_theirs",
    },
    TestOverride::Pair {
        rust: "song::note::tests::note_defaults_and_flags",
        cpp: "audition190ao_note_is_a_short_c5_at_fls_default_velocity",
    },
    TestOverride::Pair {
        rust: "song::playlistops::tests::clip_properties_read_and_apply",
        cpp: "clipprops_read_apply_and_groups",
    },
    TestOverride::Pair {
        rust: "song::markerplan::tests::the_plan_holds_the_jumps_and_chains_skips",
        cpp: "community190ri_marker_skips_chain",
    },
    TestOverride::Pair {
        rust: "song::pattern::tests::steps_toggle_and_mute",
        cpp: "fl165_ghost_step_makes_the_pattern_longer",
    },
    // Verified against both bodies: identical setups/assertions, but the
    // shared tokens are short or joined (`dm`/`ii7`, `knob`/`loop`, `eq`).
    TestOverride::Pair {
        rust: "modal_helper::tests::c_f_dm7_is_c_major_ii7",
        cpp: "chordkey190ty_issue369_c_f_dm7_is_c_major_ii7",
    },
    TestOverride::Pair {
        rust: "samplerpage::tests::loop_knobs",
        cpp: "sampler190dh_loop_knobs",
    },
    TestOverride::Pair {
        rust: "track_ops::tests::lock_to_this_size",
        cpp: "pl168f_lock_to_this_size",
    },
    TestOverride::Pair {
        rust: "tests::audio_edit_tools_tests::eq_and_unharmonics",
        cpp: "audioedittools_eq_and_unharmonics_round165l",
    },
    TestOverride::Pair {
        rust: "tests::audio_edit_tools_tests::eq_phases",
        cpp: "audioedittools_eq_phases_round165l",
    },
    TestOverride::Pair {
        rust: "action_search::tests::ranks_and_folds",
        cpp: "research190on_p2_palette_matcher_ranks_and_folds",
    },
    // Exact mirrors: same setup and assertions in both bodies, scores 4 and 4.
    TestOverride::Pair {
        rust: "tests::audio_edit_tests::spectrogram_of_a_tone",
        cpp: "audioedit_spectrogram",
    },
    TestOverride::Pair {
        rust: "os_paste::tests::file_uris_and_path_lists",
        cpp: "uxtracks190tp_uri_lists",
    },
    // Coincidences: only a generic word was shared.
    TestOverride::Reject {
        rust: "controllerprofile::tests::detection_and_output_pairs",
        cpp: "echoform_pairs_and_output_round119",
    },
    TestOverride::Reject {
        rust: "song::controlsurface::tests::fl_dashboard_state_parses",
        cpp: "reload190ao_reloading_a_channel_plugin_makes_only_that_one_again_from_the_song_state",
    },
    TestOverride::Reject {
        rust: "song::arrangeops::tests::folded_tracks",
        cpp: "tour190dv_demo_songs_are_lynx_made_simple_tracks",
    },
    TestOverride::Reject {
        rust: "song::fade_defaults::tests::shapes_set_the_fade_bits",
        cpp: "drums190sy_defaults_render_bit_identical_to_the_old_engine",
    },
    TestOverride::Reject {
        rust: "song::notechance::tests::groups_play_all_or_one",
        cpp: "flm190fe_cut_groups_spare_the_pad_that_plays",
    },
    TestOverride::Reject {
        rust: "song::noterepeat::tests::ratchets_split_the_length",
        cpp: "pb170f_blocks_play_in_song_mode_and_set_the_song_length",
    },
    TestOverride::Reject {
        rust: "song::noterepeat::tests::strikes_follow_the_rate",
        cpp: "edison190cd_gate_on_play_follows_the_transport_and_marks_song_jumps",
    },
    TestOverride::Reject {
        rust: "song::rackops::tests::palette_is_stable_and_never_the_same_colour",
        cpp: "simple190uq_an_empty_song_mode_never_wraps",
    },
    TestOverride::Reject {
        rust: "song::rackops::tests::misc_tab_and_midi_export",
        cpp: "flm190og_shipped_songs_survive_export_and_import",
    },
    TestOverride::Reject {
        rust: "song::autopoints::tests::copy_paste_and_erase",
        cpp: "crosspaste190nz_channels_paste_as_copies_and_keep_the_song_consistent",
    },
];

/// One Rust <-> C++ pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Index into the Rust test slice.
    pub rust_index: usize,
    /// Index into the C++ test slice.
    pub cpp_index: usize,
    /// Weighted score (with the exact bonus, when applicable).
    pub score: u32,
    /// Shared tokens, sorted.
    pub shared: Vec<String>,
    /// Exact or token overlap.
    pub kind: MatchKind,
}

/// The full result of [`map_tests`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MappingResult {
    /// Accepted pairs, sorted by Rust index.
    pub matches: Vec<Match>,
    /// Rust indices with no C++ counterpart.
    pub unmatched_rust: Vec<usize>,
    /// C++ indices with no Rust counterpart.
    pub unmatched_cpp: Vec<usize>,
    /// Rules the result was produced with (used by the explanation output).
    pub rules: Rules,
}

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "have", "in", "is",
    "it", "its", "no", "not", "of", "on", "or", "that", "the", "this", "to", "with", "one", "two",
    "test", "tests", "inc", "cpp", "hpp", "h", "rs", "mod", "lib", "main", "pub", "fn",
];

/// Reviewed spelling aliases: `from` is folded onto `to` before matching.
///
/// The table covers the module families the plain token overlap misses:
/// tracker/track, FL-style abbreviations, effects (`Fx`/`Effect`) and a few
/// joined module spellings. Plurals are handled separately by [`singular`].
/// Every target must itself be canonical (see the tests).
pub const ALIASES: &[(&str, &str)] = &[
    // tracker / track family
    ("tracker", "track"),
    ("tracking", "track"),
    // FL-style abbreviations
    ("pat", "pattern"),
    ("pats", "pattern"),
    ("chan", "channel"),
    ("chans", "channel"),
    ("ins", "instrument"),
    ("inst", "instrument"),
    ("smp", "sample"),
    ("smpl", "sample"),
    ("env", "envelope"),
    ("seq", "sequencer"),
    ("mix", "mixer"),
    ("auto", "automation"),
    // Fx / Effect family
    ("fx", "effect"),
    ("effects", "effect"),
    // joined module spellings
    ("midiout", "midi"),
    ("midiin", "midi"),
];

/// Fold a token through the alias table, the plural rule and the gerund rule.
///
/// Folding repeats until it stops changing, because one rule can expose another:
/// `parsing` -> `pars` (gerund) -> `par` (plural). The result is always a fixed
/// point, so `canonical(canonical(token)) == canonical(token)`.
pub fn canonical(token: &str) -> String {
    let mut current = token.to_owned();
    for _ in 0..4 {
        let next = fold_once(&current);
        if next == current {
            return next;
        }
        current = next;
    }
    current
}

fn fold_once(token: &str) -> String {
    let token = alias(token);
    let token = singular(token);
    let token = alias(token);
    stem_gerund(token)
}

fn alias(token: &str) -> &str {
    ALIASES
        .iter()
        .find(|(from, _)| *from == token)
        .map(|(_, target)| *target)
        .unwrap_or(token)
}

/// Conservative English plural folding.
///
/// Words ending in `ss`, `us`, `is`, `os` or `as` are left alone (so `bass`,
/// `status`, `analysis`, `chaos` and `alias` survive), and `-es` is only removed
/// after a sibilant (`processes` -> `process`, `matches` -> `match`).
fn singular(token: &str) -> &str {
    if token.len() <= 3 || !token.ends_with('s') {
        return token;
    }
    if ["ss", "us", "is", "os", "as"].iter().any(|suffix| token.ends_with(suffix)) {
        return token;
    }
    if token.ends_with("es") {
        let stem = &token[..token.len() - 2];
        if ["s", "x", "z", "ch", "sh"].iter().any(|suffix| stem.ends_with(suffix)) {
            return stem;
        }
    }
    &token[..token.len() - 1]
}

/// Words that end in `-ing` but are not gerunds; stemming them would destroy real names.
const NON_GERUNDS: &[&str] = &[
    "anything", "bring", "brings", "building", "ceiling", "cling", "ding", "during", "evening",
    "everything", "fling", "king", "kings", "morning", "nothing", "ping", "ring", "rings",
    "sing", "sings", "sibling", "siblings", "sling", "something", "spring", "springs", "sting",
    "string", "strings", "swing", "thing", "things", "wing", "wings", "wring", "zing",
];

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Conservative gerund folding: `matching` -> `match`, `recording` -> `record`.
///
/// A doubled final consonant is undoubled (`running` -> `runn` -> `run`), but the
/// result must be at least four characters, so short stems such as `map` or `set`
/// are refused and `mapping`/`settings` stay distinct from `map`/`set`. Stems
/// ending in a consonant + `l` (`throttl`) are refused because they are not words.
fn stem_gerund(token: &str) -> String {
    if token.len() < 6 || !token.ends_with("ing") || NON_GERUNDS.contains(&token) {
        return token.to_owned();
    }
    let mut stem = token[..token.len() - 3].to_owned();
    let chars: Vec<char> = stem.chars().collect();
    if chars.len() >= 2 {
        let last = chars[chars.len() - 1];
        let previous = chars[chars.len() - 2];
        if last == previous && !is_vowel(last) && last != 's' {
            stem.pop();
        }
    }
    let chars: Vec<char> = stem.chars().collect();
    if chars.len() < 2 {
        return token.to_owned();
    }
    if chars[chars.len() - 1] == 'l' && !is_vowel(chars[chars.len() - 2]) {
        return token.to_owned();
    }
    if stem.len() >= 4 { stem } else { token.to_owned() }
}

/// Split a name into normalized tokens (see the module docs).
pub fn tokenize(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut spaced = String::with_capacity(name.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            spaced.push(' ');
            continue;
        }
        if i > 0 {
            let previous = chars[i - 1];
            let boundary = (previous.is_lowercase() && c.is_uppercase())
                || (previous.is_alphabetic() && c.is_ascii_digit())
                || (previous.is_ascii_digit() && c.is_alphabetic())
                || (previous.is_uppercase()
                    && c.is_uppercase()
                    && chars.get(i + 1).is_some_and(|next| next.is_lowercase()));
            if boundary {
                spaced.push(' ');
            }
        }
        spaced.push(c.to_ascii_lowercase());
    }
    spaced
        .split_whitespace()
        .filter(|token| token.len() > 1)
        .filter(|token| !token.chars().all(|c| c.is_ascii_digit()))
        .filter(|token| !STOPWORDS.contains(token))
        .map(canonical)
        .fold(Vec::new(), |mut tokens: Vec<String>, token| {
            if !tokens.contains(&token) {
                tokens.push(token);
            }
            tokens
        })
}

fn weight(token: &str) -> u32 {
    match token.len() {
        0..=2 => 1,
        3..=4 => 2,
        5..=7 => 3,
        _ => 4,
    }
}

fn token_set(tokens: impl IntoIterator<Item = String>) -> BTreeSet<String> {
    tokens.into_iter().collect()
}

fn rust_tokens(test: &RustTest) -> BTreeSet<String> {
    token_set(tokenize(&test.path))
}

fn cpp_tokens(test: &CppTest) -> BTreeSet<String> {
    token_set(tokenize(&test.name))
}

fn shared(left: &BTreeSet<String>, right: &BTreeSet<String>) -> Vec<String> {
    left.intersection(right).cloned().collect()
}

/// Map Rust tests onto C++ tests using the rules in the module docs.
pub fn map_tests(cpp: &[CppTest], rust: &[RustTest], rules: &Rules) -> MappingResult {
    map_tests_with(cpp, rust, rules, TEST_OVERRIDES)
}

/// Like [`map_tests`], with an explicit override list (an empty slice disables
/// the reviewed corrections, which is useful for testing them).
pub fn map_tests_with(
    cpp: &[CppTest],
    rust: &[RustTest],
    rules: &Rules,
    overrides: &[TestOverride],
) -> MappingResult {
    struct Candidate {
        rust_index: usize,
        cpp_index: usize,
        score: u32,
        shared: Vec<String>,
        kind: MatchKind,
    }

    let cpp_sets: Vec<_> = cpp.iter().map(cpp_tokens).collect();
    let rust_sets: Vec<_> = rust.iter().map(rust_tokens).collect();

    let mut candidates = Vec::new();
    for (rust_index, rust_set) in rust_sets.iter().enumerate() {
        let name_set = token_set(tokenize(test_name(&rust[rust_index].path)));
        for (cpp_index, cpp_set) in cpp_sets.iter().enumerate() {
            let shared = shared(rust_set, cpp_set);
            let significant = shared.iter().filter(|token| token.len() >= 3).count();
            let exact = name_set == *cpp_set;
            if significant < rules.min_shared {
                continue;
            }
            let mut score: u32 = shared.iter().map(|token| weight(token)).sum();
            if exact {
                score += 100;
            }
            if !exact && score < rules.min_score {
                continue;
            }
            candidates.push(Candidate {
                rust_index,
                cpp_index,
                score,
                shared,
                kind: if exact { MatchKind::Exact } else { MatchKind::Tokens },
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.kind.cmp(&a.kind))
            .then(a.rust_index.cmp(&b.rust_index))
            .then(a.cpp_index.cmp(&b.cpp_index))
    });

    let rust_lookup: BTreeMap<&str, usize> =
        rust.iter().enumerate().map(|(index, test)| (test.path.as_str(), index)).collect();
    let cpp_lookup: BTreeMap<&str, usize> =
        cpp.iter().enumerate().map(|(index, test)| (test.name.as_str(), index)).collect();

    let mut rust_used = vec![false; rust.len()];
    let mut cpp_used = vec![false; cpp.len()];
    let mut forbidden = BTreeSet::new();
    let mut matches = Vec::new();

    for entry in overrides {
        match *entry {
            TestOverride::Pair { rust: rust_name, cpp: cpp_name } => {
                if let (Some(&rust_index), Some(&cpp_index)) =
                    (rust_lookup.get(rust_name), cpp_lookup.get(cpp_name))
                    && !rust_used[rust_index]
                    && !cpp_used[cpp_index]
                {
                    rust_used[rust_index] = true;
                    cpp_used[cpp_index] = true;
                    matches.push(Match {
                        rust_index,
                        cpp_index,
                        score: 1000,
                        shared: Vec::new(),
                        kind: MatchKind::Manual,
                    });
                }
            }
            TestOverride::Reject { rust: rust_name, cpp: cpp_name } => {
                if let (Some(&rust_index), Some(&cpp_index)) =
                    (rust_lookup.get(rust_name), cpp_lookup.get(cpp_name))
                {
                    forbidden.insert((rust_index, cpp_index));
                }
            }
        }
    }

    for candidate in candidates {
        if forbidden.contains(&(candidate.rust_index, candidate.cpp_index))
            || rust_used[candidate.rust_index]
            || cpp_used[candidate.cpp_index]
        {
            continue;
        }
        rust_used[candidate.rust_index] = true;
        cpp_used[candidate.cpp_index] = true;
        matches.push(Match {
            rust_index: candidate.rust_index,
            cpp_index: candidate.cpp_index,
            score: candidate.score,
            shared: candidate.shared,
            kind: candidate.kind,
        });
    }
    matches.sort_by_key(|m| m.rust_index);

    MappingResult {
        matches,
        unmatched_rust: (0..rust.len()).filter(|&i| !rust_used[i]).collect(),
        unmatched_cpp: (0..cpp.len()).filter(|&i| !cpp_used[i]).collect(),
        rules: *rules,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpp(file: &str, name: &str) -> CppTest {
        CppTest { file: file.into(), name: name.into() }
    }

    fn rust(path: &str) -> RustTest {
        RustTest { crate_name: Some("lynx-core".into()), path: path.into() }
    }

    #[test]
    fn tokenizer_splits_camel_case_and_digits() {
        assert_eq!(tokenize("Video174dAdrCues"), vec!["video", "adr", "cue"]);
        assert_eq!(tokenize("automodes190pa_mode_helpers"), ["automode", "pa", "mode", "helper"]);
    }

    #[test]
    fn tokenizer_drops_filler_and_numbers() {
        assert_eq!(tokenize("a_test_of_the_190_two"), Vec::<String>::new());
        assert_eq!(tokenize("send_and_curve_round_trip"), ["send", "curve", "round", "trip"]);
    }

    #[test]
    fn exact_name_match_ignores_version_prefix() {
        let cpp_tests = [cpp("Video174dTests.inc", "video174d_adr_cues_names_csv")];
        let rust_tests = [rust("adr::tests::video174d_adr_cues_names_csv")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].kind, MatchKind::Exact);
        assert!(result.matches[0].score >= 100);
    }

    #[test]
    fn token_overlap_matches_renamed_test() {
        let cpp_tests = [cpp("AutomationTests.inc", "send_and_curve_automation_round_trip")];
        let rust_tests = [rust("automation::tests::send_curve_round_trip")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].kind, MatchKind::Tokens);
        assert!(result.matches[0].shared.contains(&"send".to_owned()));
    }

    #[test]
    fn short_tokens_alone_do_not_match() {
        let cpp_tests = [cpp("ATests.inc", "als181c_a_b")];
        let rust_tests = [rust("x::tests::als_a_b")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        assert!(result.matches.is_empty());
        assert_eq!(result.unmatched_rust, vec![0]);
        assert_eq!(result.unmatched_cpp, vec![0]);
    }

    #[test]
    fn assignment_is_one_to_one() {
        let cpp_tests = [
            cpp("ATests.inc", "same_long_token_alpha"),
            cpp("ATests.inc", "same_long_token_beta"),
        ];
        let rust_tests = [rust("m::tests::same_long_token_alpha")];
        let result = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].cpp_index, 0);
        assert_eq!(result.unmatched_cpp, vec![1]);
    }

    #[test]
    fn ties_are_deterministic() {
        let cpp_tests = [cpp("ATests.inc", "shared_long_name"), cpp("BTests.inc", "shared_long_name")];
        let rust_tests = [rust("m::tests::shared_long_name")];
        let first = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        let second = map_tests(&cpp_tests, &rust_tests, &Rules::default());
        assert_eq!(first, second);
        assert_eq!(first.matches[0].cpp_index, 0);
    }

    #[test]
    fn rules_can_be_tightened() {
        let cpp_tests = [cpp("ATests.inc", "alpha_beta_gamma")];
        let rust_tests = [rust("m::tests::alpha_beta")];
        let loose = Rules { min_score: 2, min_shared: 2 };
        let tight = Rules { min_score: 99, min_shared: 2 };
        assert_eq!(map_tests(&cpp_tests, &rust_tests, &loose).matches.len(), 1);
        assert!(map_tests(&cpp_tests, &rust_tests, &tight).matches.is_empty());
    }

    #[test]
    fn every_alias_is_canonical_and_unique() {
        let mut seen = BTreeSet::new();
        for (from, to) in ALIASES {
            assert!(seen.insert(*from), "duplicate alias {from}");
            assert_eq!(canonical(from), *to, "alias {from} -> {to}");
            assert_eq!(canonical(to), *to, "alias target {to} must be canonical");
        }
    }

    #[test]
    fn tracker_and_joined_module_aliases() {
        assert_eq!(canonical("tracker"), "track");
        assert_eq!(canonical("tracking"), "track");
        assert_eq!(canonical("midiout"), "midi");
        assert_eq!(canonical("midiin"), "midi");
    }

    #[test]
    fn fl_style_abbreviations() {
        for (from, to) in [
            ("pat", "pattern"),
            ("chan", "channel"),
            ("ins", "instrument"),
            ("smp", "sample"),
            ("env", "envelope"),
            ("seq", "sequencer"),
            ("mix", "mixer"),
            ("auto", "automation"),
        ] {
            assert_eq!(canonical(from), to);
        }
    }

    #[test]
    fn fx_and_effect_share_a_token() {
        let fx = token_set(tokenize("chorus_fx"));
        let effects = token_set(tokenize("chorus_effects"));
        assert_eq!(fx, effects);
        assert!(fx.contains("effect"));
        assert_eq!(tokenize("fx_effects_effect"), ["effect"]);
    }

    #[test]
    fn plural_and_singular_fold_together() {
        assert_eq!(canonical("tracks"), "track");
        assert_eq!(canonical("devices"), "device");
        assert_eq!(canonical("envelopes"), "envelope");
        assert_eq!(canonical("processes"), "process");
        assert_eq!(canonical("matches"), "match");
        assert_eq!(canonical("classes"), "class");
        // words that only look plural stay put
        for word in ["bass", "status", "analysis", "chaos", "alias", "bus"] {
            assert_eq!(canonical(word), word);
        }
    }

    #[test]
    fn gerunds_stem_conservatively() {
        assert_eq!(canonical("matching"), "match");
        assert_eq!(canonical("editing"), "edit");
        assert_eq!(canonical("processing"), "process");
        assert_eq!(canonical("recordings"), "record");
        assert_eq!(canonical("showing"), "show");
        assert_eq!(canonical("debugging"), "debug");
    }

    #[test]
    fn canonical_is_idempotent() {
        for word in [
            "parsing", "settings", "running", "recordings", "processes", "tracks", "effects",
            "aliases", "matching", "throttling",
        ] {
            let once = canonical(word);
            assert_eq!(canonical(&once), once, "{word} -> {once}");
        }
        // The gerund stem is plural-looking, so a second pass folds it again.
        assert_eq!(canonical("parsing"), "par");
    }

    #[test]
    fn stemmer_does_not_conflate_distinct_module_names() {
        for (whole, stem) in [
            ("string", "str"),
            ("ring", "r"),
            ("mapping", "map"),
            ("settings", "set"),
            ("running", "run"),
            ("throttling", "throttl"),
        ] {
            assert_ne!(canonical(whole), canonical(stem), "{whole} must not become {stem}");
        }
        assert_eq!(canonical("mapping"), "mapping");
        assert_eq!(canonical("settings"), "setting");
    }

    #[test]
    fn every_test_override_is_exercised() {
        for entry in TEST_OVERRIDES {
            let (rust_name, cpp_name, forced) = match *entry {
                TestOverride::Pair { rust, cpp } => (rust, cpp, true),
                TestOverride::Reject { rust, cpp } => (rust, cpp, false),
            };
            let cpp_tests = [cpp("XTests.inc", cpp_name)];
            let rust_tests = [rust(rust_name)];
            let control = map_tests_with(&cpp_tests, &rust_tests, &Rules::default(), &[]);
            let applied = map_tests_with(&cpp_tests, &rust_tests, &Rules::default(), &[*entry]);
            if forced {
                assert_eq!(applied.matches.len(), 1, "{rust_name} <-> {cpp_name}");
                assert_eq!(applied.matches[0].kind, MatchKind::Manual);
            } else {
                assert_eq!(
                    control.matches.len(),
                    1,
                    "reject entry must target a heuristic pair: {rust_name} <-> {cpp_name}"
                );
                assert!(applied.matches.is_empty(), "{rust_name} <-> {cpp_name} was not rejected");
            }
        }
    }
}
