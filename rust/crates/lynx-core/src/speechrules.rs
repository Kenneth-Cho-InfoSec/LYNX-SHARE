//! LYNX's speech synthesizer: the text front end (round 168b). Numbers spelled out, a small
//! dictionary of common words English letter-to-sound rules do not get right, and context rules
//! in the style of the public-domain US Naval Research Laboratory report "Automatic translation
//! of English text to phonetics by means of letter-to-sound rules" (Elovitz, Johnson, McHugh &
//! Shore, NRL Report 7948, 1976), written out for LYNX. Port of `core/SpeechRules.cpp`.
//!
//! Only the text front end exposed for tests in `core/Speech.h` lives here (`spell_number` and
//! `to_phonemes`); the formant voice that consumes the phonemes is `Speech.cpp`'s.

const ONES: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: &[&str] = &["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn spell_below_thousand(v: i32, out: &mut String) {
    let add = |out: &mut String, w: &str| {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    };
    let mut v = v;
    if v >= 100 {
        add(out, ONES[(v / 100) as usize]);
        add(out, "hundred");
        v %= 100;
        if v == 0 {
            return;
        }
    }
    if v < 20 {
        add(out, ONES[v as usize]);
    } else {
        add(out, TENS[(v / 10) as usize]);
        if v % 10 != 0 {
            add(out, ONES[(v % 10) as usize]);
        }
    }
}

/// Numbers spelled out ("10" -> "ten", "1999" -> "one thousand nine hundred ninety nine").
pub fn spell_number(value: i64) -> String {
    if value < 0 {
        return format!("minus {}", spell_number(value.unsigned_abs() as i64));
    }
    if value == 0 {
        return "zero".to_string();
    }
    const SCALES: &[&str] = &["", "thousand", "million", "billion"];
    let mut groups: Vec<i32> = Vec::new();
    let mut v = value;
    while v > 0 && groups.len() < 4 {
        groups.push((v % 1000) as i32);
        v /= 1000;
    }
    let mut out = String::new();
    for g in (0..groups.len()).rev() {
        if groups[g] == 0 {
            continue;
        }
        let mut part = String::new();
        spell_below_thousand(groups[g], &mut part);
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&part);
        if g > 0 {
            out.push(' ');
            out.push_str(SCALES[g]);
        }
    }
    out
}

const DICTIONARY: &[(&str, &str)] = &[
    ("a", "AX"),
    ("an", "AE1 N"),
    ("and", "AE1 N D"),
    ("are", "AA1 R"),
    ("as", "AE1 Z"),
    ("at", "AE1 T"),
    ("be", "B IY1"),
    ("been", "B IH1 N"),
    ("by", "B AY1"),
    ("do", "D UW1"),
    ("does", "D AH1 Z"),
    ("done", "D AH1 N"),
    ("for", "F AO1 R"),
    ("from", "F R AH1 M"),
    ("go", "G OW1"),
    ("has", "HH AE1 Z"),
    ("have", "HH AE1 V"),
    ("he", "HH IY1"),
    ("i", "AY1"),
    ("i'm", "AY1 M"),
    ("is", "IH1 Z"),
    ("it", "IH1 T"),
    ("its", "IH1 T S"),
    ("me", "M IY1"),
    ("my", "M AY1"),
    ("no", "N OW1"),
    ("of", "AX V"),
    ("oh", "OW1"),
    ("on", "AA1 N"),
    ("one", "W AH1 N"),
    ("or", "AO1 R"),
    ("says", "S EH1 Z"),
    ("said", "S EH1 D"),
    ("she", "SH IY1"),
    ("so", "S OW1"),
    ("some", "S AH1 M"),
    ("the", "DH AX"),
    ("there", "DH EH1 R"),
    ("their", "DH EH1 R"),
    ("they", "DH EY1"),
    ("to", "T UW1"),
    ("too", "T UW1"),
    ("two", "T UW1"),
    ("us", "AH1 S"),
    ("was", "W AH1 Z"),
    ("we", "W IY1"),
    ("were", "W ER1"),
    ("what", "W AH1 T"),
    ("where", "W EH1 R"),
    ("who", "HH UW1"),
    ("whose", "HH UW1 Z"),
    ("why", "W AY1"),
    ("with", "W IH1 DH"),
    ("would", "W UH1 D"),
    ("could", "K UH1 D"),
    ("should", "SH UH1 D"),
    ("you", "Y UW1"),
    ("your", "Y AO1 R"),
    ("yours", "Y AO1 R Z"),
    ("yo", "Y OW1"),
    ("ya", "Y AX"),
    ("yes", "Y EH1 S"),
    ("eight", "EY1 T"),
    ("four", "F AO1 R"),
    ("nine", "N AY1 N"),
    ("once", "W AH1 N S"),
    ("any", "EH1 N IY"),
    ("many", "M EH1 N IY"),
    ("only", "OW1 N L IY"),
    ("every", "EH1 V R IY"),
    ("very", "V EH1 R IY"),
    ("again", "AX G EH1 N"),
    ("against", "AX G EH1 N S T"),
    ("about", "AX B AW1 T"),
    ("because", "B IH K AO1 Z"),
    ("into", "IH1 N T UW"),
    ("people", "P IY1 P AX L"),
    ("friend", "F R EH1 N D"),
    ("give", "G IH1 V"),
    ("live", "L IH1 V"),
    ("love", "L AH1 V"),
    ("move", "M UW1 V"),
    ("moves", "M UW1 V Z"),
    ("come", "K AH1 M"),
    ("none", "N AH1 N"),
    ("gone", "G AO1 N"),
    ("know", "N OW1"),
    ("new", "N UW1"),
    ("knew", "N UW1"),
    ("now", "N AW1"),
    ("how", "HH AW1"),
    ("own", "OW1 N"),
    ("low", "L OW1"),
    ("show", "SH OW1"),
    ("slow", "S L OW1"),
    ("flow", "F L OW1"),
    ("bass", "B EY1 S"),
    ("base", "B EY1 S"),
    ("music", "M Y UW1 Z IH K"),
    ("rhythm", "R IH1 DH AX M"),
    ("groove", "G R UW1 V"),
    ("dance", "D AE1 N S"),
    ("party", "P AA1 R T IY"),
    ("beat", "B IY1 T"),
    ("speech", "S P IY1 CH"),
    ("voice", "V OY1 S"),
    ("hello", "HH AX L OW1"),
    ("okay", "OW K EY1"),
    ("ok", "OW K EY1"),
    ("dj", "D IY1 JH EY"),
    ("studio", "S T UW1 D IY OW"),
    ("computer", "K AX M P Y UW1 T ER"),
    ("robot", "R OW1 B AA T"),
    ("robots", "R OW1 B AA T S"),
    ("human", "HH Y UW1 M AX N"),
    ("alien", "EY1 L IY AX N"),
    ("machine", "M AX SH IY1 N"),
    ("system", "S IH1 S T AX M"),
    ("world", "W ER1 L D"),
    ("girl", "G ER1 L"),
    ("woman", "W UH1 M AX N"),
    ("women", "W IH1 M AX N"),
    ("listen", "L IH1 S AX N"),
    ("heart", "HH AA1 R T"),
    ("real", "R IY1 L"),
    ("ready", "R EH1 D IY"),
    ("baby", "B EY1 B IY"),
    ("put", "P UH1 T"),
    ("push", "P UH1 SH"),
    ("pull", "P UH1 L"),
    ("full", "F UH1 L"),
    ("generator", "JH EH1 N ER EY T ER"),
    ("problem", "P R AA1 B L AX M"),
    ("future", "F Y UW1 CH ER"),
    ("the", "DH AX"),
    ("this", "DH IH1 S"),
    ("that", "DH AE1 T"),
    ("then", "DH EH1 N"),
    ("than", "DH AE1 N"),
    ("them", "DH EH1 M"),
    ("these", "DH IY1 Z"),
    ("those", "DH OW1 Z"),
    ("thus", "DH AH1 S"),
    ("though", "DH OW1"),
    ("through", "TH R UW1"),
    ("lynx", "L IH1 NG K S"),
    ("share", "SH EH1 R"),
    ("zed", "Z EH1 D"),
    ("fruity", "F R UW1 T IY"),
    ("loops", "L UW1 P S"),
    ("synth", "S IH1 N TH"),
    ("video", "V IH1 D IY OW"),
    ("audio", "AO1 D IY OW"),
    ("radio", "R EY1 D IY OW"),
    ("ladies", "L EY1 D IY Z"),
    ("house", "HH AW1 S"),
    ("mouth", "M AW1 TH"),
    ("sound", "S AW1 N D"),
    ("sounds", "S AW1 N D Z"),
    ("down", "D AW1 N"),
    ("star", "S T AA1 R"),
    ("freedom", "F R IY1 D AX M"),
    ("don't", "D OW1 N T"),
    ("can't", "K AE1 N T"),
    ("won't", "W OW1 N T"),
    ("it's", "IH1 T S"),
    ("what's", "W AH1 T S"),
    ("let's", "L EH1 T S"),
];

struct Rule { left: &'static str, matched: &'static str, right: &'static str, out: &'static str }

const RULES_A: &[Rule] = &[
    Rule { left: "", matched: "a", right: " ", out: "AX" },
    Rule { left: " ", matched: "are", right: " ", out: "AA R" },
    Rule { left: " ", matched: "ar", right: "o", out: "AX R" },
    Rule { left: "", matched: "ar", right: "#", out: "EH R" },
    Rule { left: "^", matched: "as", right: "#", out: "EY S" },
    Rule { left: "", matched: "a", right: "wa", out: "AX" },
    Rule { left: "", matched: "aw", right: "", out: "AO" },
    Rule { left: " :", matched: "any", right: "", out: "EH N IY" },
    Rule { left: "", matched: "a", right: "^+#", out: "EY" },
    Rule { left: "#:", matched: "ally", right: "", out: "AX L IY" },
    Rule { left: " ", matched: "al", right: "#", out: "AX L" },
    Rule { left: "", matched: "again", right: "", out: "AX G EH N" },
    Rule { left: "#:", matched: "ag", right: "e", out: "IH JH" },
    Rule { left: "", matched: "a", right: "^+:#", out: "AE" },
    Rule { left: " :", matched: "a", right: "^+ ", out: "EY" },
    Rule { left: "", matched: "a", right: "^%", out: "EY" },
    Rule { left: " ", matched: "arr", right: "", out: "AX R" },
    Rule { left: "", matched: "arr", right: "", out: "AE R" },
    Rule { left: " :", matched: "ar", right: " ", out: "AA R" },
    Rule { left: "", matched: "ar", right: " ", out: "ER" },
    Rule { left: "", matched: "ar", right: "", out: "AA R" },
    Rule { left: "", matched: "air", right: "", out: "EH R" },
    Rule { left: "", matched: "ai", right: "", out: "EY" },
    Rule { left: "", matched: "ay", right: "", out: "EY" },
    Rule { left: "", matched: "au", right: "", out: "AO" },
    Rule { left: "#:", matched: "al", right: " ", out: "AX L" },
    Rule { left: "#:", matched: "als", right: " ", out: "AX L Z" },
    Rule { left: "", matched: "alk", right: "", out: "AO K" },
    Rule { left: "", matched: "al", right: "^", out: "AO L" },
    Rule { left: " :", matched: "able", right: "", out: "EY B AX L" },
    Rule { left: "", matched: "able", right: "", out: "AX B AX L" },
    Rule { left: "", matched: "ang", right: "+", out: "EY N JH" },
    Rule { left: "", matched: "a", right: "", out: "AE" },
];
const RULES_B: &[Rule] = &[
    Rule { left: " ", matched: "be", right: "^#", out: "B IH" },
    Rule { left: "", matched: "being", right: "", out: "B IY IH NG" },
    Rule { left: " ", matched: "both", right: " ", out: "B OW TH" },
    Rule { left: " ", matched: "bus", right: "#", out: "B IH Z" },
    Rule { left: "", matched: "buil", right: "", out: "B IH L" },
    Rule { left: "", matched: "bb", right: "", out: "B" },
    Rule { left: "", matched: "b", right: "", out: "B" },
];
const RULES_C: &[Rule] = &[
    Rule { left: " ", matched: "ch", right: "^", out: "K" },
    Rule { left: "^e", matched: "ch", right: "", out: "K" },
    Rule { left: "", matched: "ch", right: "", out: "CH" },
    Rule { left: " s", matched: "ci", right: "#", out: "S AY" },
    Rule { left: "", matched: "ci", right: "a", out: "SH" },
    Rule { left: "", matched: "ci", right: "o", out: "SH" },
    Rule { left: "", matched: "ci", right: "en", out: "SH" },
    Rule { left: "", matched: "c", right: "+", out: "S" },
    Rule { left: "", matched: "ck", right: "", out: "K" },
    Rule { left: "", matched: "com", right: "%", out: "K AH M" },
    Rule { left: "", matched: "cc", right: "+", out: "K S" },
    Rule { left: "", matched: "cc", right: "", out: "K" },
    Rule { left: "", matched: "c", right: "", out: "K" },
];
const RULES_D: &[Rule] = &[
    Rule { left: "#:", matched: "ded", right: " ", out: "D IH D" },
    Rule { left: ".e", matched: "d", right: " ", out: "D" },
    Rule { left: "#:^e", matched: "d", right: " ", out: "T" },
    Rule { left: " ", matched: "de", right: "^#", out: "D IH" },
    Rule { left: " ", matched: "do", right: " ", out: "D UW" },
    Rule { left: " ", matched: "does", right: "", out: "D AH Z" },
    Rule { left: " ", matched: "doing", right: "", out: "D UW IH NG" },
    Rule { left: " ", matched: "dow", right: "", out: "D AW" },
    Rule { left: "", matched: "du", right: "a", out: "JH UW" },
    Rule { left: "", matched: "dd", right: "", out: "D" },
    Rule { left: "", matched: "d", right: "", out: "D" },
];
const RULES_E: &[Rule] = &[
    Rule { left: "#:", matched: "e", right: " ", out: "" },
    Rule { left: "'^:", matched: "e", right: " ", out: "" },
    Rule { left: " :", matched: "e", right: " ", out: "IY" },
    Rule { left: "#", matched: "ed", right: " ", out: "D" },
    Rule { left: "#:", matched: "e", right: "d ", out: "" },
    Rule { left: "", matched: "ev", right: "er", out: "EH V" },
    Rule { left: "", matched: "e", right: "^%", out: "IY" },
    Rule { left: "", matched: "eri", right: "#", out: "IY R IY" },
    Rule { left: "", matched: "eri", right: "", out: "EH R IH" },
    Rule { left: "#:", matched: "er", right: "#", out: "ER" },
    Rule { left: "", matched: "er", right: "#", out: "EH R" },
    Rule { left: "", matched: "er", right: "", out: "ER" },
    Rule { left: " ", matched: "even", right: "", out: "IY V EH N" },
    Rule { left: "#:", matched: "e", right: "w", out: "" },
    Rule { left: "@", matched: "ew", right: "", out: "UW" },
    Rule { left: "", matched: "ew", right: "", out: "Y UW" },
    Rule { left: "", matched: "e", right: "o", out: "IY" },
    Rule { left: "#:&", matched: "es", right: " ", out: "IH Z" },
    Rule { left: "#:", matched: "e", right: "s ", out: "" },
    Rule { left: "#:", matched: "ely", right: " ", out: "L IY" },
    Rule { left: "#:", matched: "ement", right: "", out: "M EH N T" },
    Rule { left: "", matched: "eful", right: "", out: "F UH L" },
    Rule { left: "", matched: "ee", right: "", out: "IY" },
    Rule { left: "", matched: "earn", right: "", out: "ER N" },
    Rule { left: " ", matched: "ear", right: "^", out: "ER" },
    Rule { left: "", matched: "ead", right: "", out: "EH D" },
    Rule { left: "#:", matched: "ea", right: " ", out: "IY AX" },
    Rule { left: "", matched: "ea", right: "su", out: "EH" },
    Rule { left: "", matched: "ea", right: "", out: "IY" },
    Rule { left: "", matched: "eigh", right: "", out: "EY" },
    Rule { left: "", matched: "ei", right: "", out: "IY" },
    Rule { left: " ", matched: "eye", right: "", out: "AY" },
    Rule { left: "", matched: "ey", right: "", out: "IY" },
    Rule { left: "", matched: "eu", right: "", out: "Y UW" },
    Rule { left: "", matched: "e", right: "", out: "EH" },
];
const RULES_F: &[Rule] = &[
    Rule { left: "", matched: "ful", right: "", out: "F UH L" },
    Rule { left: "", matched: "ff", right: "", out: "F" },
    Rule { left: "", matched: "f", right: "", out: "F" },
];
const RULES_G: &[Rule] = &[
    Rule { left: "", matched: "giv", right: "", out: "G IH V" },
    Rule { left: " ", matched: "g", right: "i^", out: "G" },
    Rule { left: "", matched: "ge", right: "t", out: "G EH" },
    Rule { left: "su", matched: "gges", right: "", out: "G JH EH S" },
    Rule { left: "", matched: "gg", right: "", out: "G" },
    Rule { left: " b#", matched: "g", right: "", out: "G" },
    Rule { left: "", matched: "g", right: "+", out: "JH" },
    Rule { left: "", matched: "great", right: "", out: "G R EY T" },
    Rule { left: "#", matched: "gh", right: "", out: "" },
    Rule { left: "", matched: "g", right: "", out: "G" },
];
const RULES_H: &[Rule] = &[
    Rule { left: " ", matched: "hav", right: "", out: "HH AE V" },
    Rule { left: " ", matched: "here", right: "", out: "HH IY R" },
    Rule { left: " ", matched: "hour", right: "", out: "AW ER" },
    Rule { left: "", matched: "how", right: "", out: "HH AW" },
    Rule { left: "", matched: "h", right: "#", out: "HH" },
    Rule { left: "", matched: "h", right: "", out: "" },
];
const RULES_I: &[Rule] = &[
    Rule { left: " ", matched: "in", right: "", out: "IH N" },
    Rule { left: " ", matched: "i", right: " ", out: "AY" },
    Rule { left: "", matched: "in", right: "d", out: "AY N" },
    Rule { left: "", matched: "ier", right: "", out: "IY ER" },
    Rule { left: "#:r", matched: "ied", right: "", out: "IY D" },
    Rule { left: "", matched: "ied", right: " ", out: "AY D" },
    Rule { left: "", matched: "ien", right: "", out: "IY EH N" },
    Rule { left: "", matched: "ie", right: "t", out: "AY EH" },
    Rule { left: " :", matched: "i", right: "%", out: "AY" },
    Rule { left: "", matched: "i", right: "%", out: "IY" },
    Rule { left: "", matched: "ie", right: "", out: "IY" },
    Rule { left: "", matched: "i", right: "^+:#", out: "IH" },
    Rule { left: "", matched: "ir", right: "#", out: "AY R" },
    Rule { left: "", matched: "iz", right: "%", out: "AY Z" },
    Rule { left: "", matched: "is", right: "%", out: "AY Z" },
    Rule { left: "", matched: "i", right: "d%", out: "AY" },
    Rule { left: "+^", matched: "i", right: "^+", out: "IH" },
    Rule { left: "", matched: "i", right: "t%", out: "AY" },
    Rule { left: "#:^", matched: "i", right: "^+", out: "IH" },
    Rule { left: "", matched: "i", right: "^+", out: "AY" },
    Rule { left: "", matched: "ir", right: "", out: "ER" },
    Rule { left: "", matched: "igh", right: "", out: "AY" },
    Rule { left: "", matched: "ild", right: "", out: "AY L D" },
    Rule { left: "", matched: "ign", right: " ", out: "AY N" },
    Rule { left: "", matched: "ign", right: "^", out: "AY N" },
    Rule { left: "", matched: "ign", right: "%", out: "AY N" },
    Rule { left: "", matched: "ique", right: "", out: "IY K" },
    Rule { left: "", matched: "i", right: "", out: "IH" },
];
const RULES_J: &[Rule] = &[
    Rule { left: "", matched: "j", right: "", out: "JH" },
];
const RULES_K: &[Rule] = &[
    Rule { left: " ", matched: "k", right: "n", out: "" },
    Rule { left: "", matched: "k", right: "", out: "K" },
];
const RULES_L: &[Rule] = &[
    Rule { left: "", matched: "lo", right: "c#", out: "L OW" },
    Rule { left: "l", matched: "l", right: "", out: "" },
    Rule { left: "#:^", matched: "l", right: "%", out: "AX L" },
    Rule { left: "", matched: "lead", right: "", out: "L IY D" },
    Rule { left: "", matched: "l", right: "", out: "L" },
];
const RULES_M: &[Rule] = &[
    Rule { left: "", matched: "mov", right: "", out: "M UW V" },
    Rule { left: "", matched: "mm", right: "", out: "M" },
    Rule { left: "", matched: "m", right: "", out: "M" },
];
const RULES_N: &[Rule] = &[
    Rule { left: "e", matched: "ng", right: "+", out: "N JH" },
    Rule { left: "", matched: "ng", right: "r", out: "NG G" },
    Rule { left: "", matched: "ng", right: "#", out: "NG G" },
    Rule { left: "", matched: "ngl", right: "%", out: "NG G AX L" },
    Rule { left: "", matched: "ng", right: "", out: "NG" },
    Rule { left: "", matched: "nk", right: "", out: "NG K" },
    Rule { left: " ", matched: "now", right: " ", out: "N AW" },
    Rule { left: "", matched: "nn", right: "", out: "N" },
    Rule { left: "", matched: "n", right: "", out: "N" },
];
const RULES_O: &[Rule] = &[
    Rule { left: "", matched: "of", right: " ", out: "AX V" },
    Rule { left: "", matched: "orough", right: "", out: "ER OW" },
    Rule { left: "#:", matched: "or", right: " ", out: "ER" },
    Rule { left: "#:", matched: "ors", right: " ", out: "ER Z" },
    Rule { left: "", matched: "or", right: "", out: "AO R" },
    Rule { left: " ", matched: "one", right: "", out: "W AH N" },
    Rule { left: "", matched: "ow", right: "", out: "OW" },
    Rule { left: " ", matched: "over", right: "", out: "OW V ER" },
    Rule { left: "", matched: "ov", right: "", out: "AH V" },
    Rule { left: "", matched: "o", right: "^%", out: "OW" },
    Rule { left: "", matched: "o", right: "^en", out: "OW" },
    Rule { left: "", matched: "o", right: "^i#", out: "OW" },
    Rule { left: "", matched: "ol", right: "d", out: "OW L" },
    Rule { left: "", matched: "ought", right: "", out: "AO T" },
    Rule { left: "", matched: "ough", right: "", out: "AH F" },
    Rule { left: " ", matched: "ou", right: "", out: "AW" },
    Rule { left: "h", matched: "ou", right: "s#", out: "AW" },
    Rule { left: "", matched: "ous", right: "", out: "AX S" },
    Rule { left: "", matched: "our", right: "", out: "AO R" },
    Rule { left: "", matched: "ould", right: "", out: "UH D" },
    Rule { left: "^", matched: "ou", right: "^l", out: "AH" },
    Rule { left: "", matched: "oup", right: "", out: "UW P" },
    Rule { left: "", matched: "ou", right: "", out: "AW" },
    Rule { left: "", matched: "oy", right: "", out: "OY" },
    Rule { left: "", matched: "oing", right: "", out: "OW IH NG" },
    Rule { left: "", matched: "oi", right: "", out: "OY" },
    Rule { left: "", matched: "oor", right: "", out: "AO R" },
    Rule { left: "", matched: "ook", right: "", out: "UH K" },
    Rule { left: "", matched: "ood", right: "", out: "UH D" },
    Rule { left: "", matched: "oo", right: "", out: "UW" },
    Rule { left: "", matched: "o", right: "e", out: "OW" },
    Rule { left: "", matched: "o", right: " ", out: "OW" },
    Rule { left: "", matched: "oa", right: "", out: "OW" },
    Rule { left: " ", matched: "only", right: "", out: "OW N L IY" },
    Rule { left: " ", matched: "once", right: "", out: "W AH N S" },
    Rule { left: "", matched: "on't", right: "", out: "OW N T" },
    Rule { left: "c", matched: "o", right: "n", out: "AA" },
    Rule { left: "", matched: "o", right: "ng", out: "AO" },
    Rule { left: " :^", matched: "o", right: "n", out: "AH" },
    Rule { left: "i", matched: "on", right: "", out: "AX N" },
    Rule { left: "#:", matched: "on", right: " ", out: "AX N" },
    Rule { left: "#^", matched: "on", right: "", out: "AX N" },
    Rule { left: "", matched: "o", right: "st ", out: "OW" },
    Rule { left: "", matched: "of", right: "^", out: "AO F" },
    Rule { left: "", matched: "other", right: "", out: "AH DH ER" },
    Rule { left: "", matched: "oss", right: " ", out: "AO S" },
    Rule { left: "#:^", matched: "om", right: "", out: "AH M" },
    Rule { left: "", matched: "o", right: "", out: "AA" },
];
const RULES_P: &[Rule] = &[
    Rule { left: "", matched: "ph", right: "", out: "F" },
    Rule { left: "", matched: "peop", right: "", out: "P IY P" },
    Rule { left: "", matched: "pow", right: "", out: "P AW" },
    Rule { left: "", matched: "put", right: " ", out: "P UH T" },
    Rule { left: "", matched: "pp", right: "", out: "P" },
    Rule { left: "", matched: "p", right: "", out: "P" },
];
const RULES_Q: &[Rule] = &[
    Rule { left: "", matched: "quar", right: "", out: "K W AO R" },
    Rule { left: "", matched: "qu", right: "", out: "K W" },
    Rule { left: "", matched: "q", right: "", out: "K" },
];
const RULES_R: &[Rule] = &[
    Rule { left: " ", matched: "re", right: "^#", out: "R IY" },
    Rule { left: "", matched: "rr", right: "", out: "R" },
    Rule { left: "", matched: "r", right: "", out: "R" },
];
const RULES_S: &[Rule] = &[
    Rule { left: "", matched: "sh", right: "", out: "SH" },
    Rule { left: "#", matched: "sion", right: "", out: "ZH AX N" },
    Rule { left: "", matched: "some", right: "", out: "S AH M" },
    Rule { left: "#", matched: "sur", right: "#", out: "ZH ER" },
    Rule { left: "", matched: "sur", right: "#", out: "SH ER" },
    Rule { left: "#", matched: "su", right: "#", out: "ZH UW" },
    Rule { left: "#", matched: "ssu", right: "#", out: "SH UW" },
    Rule { left: "#", matched: "sed", right: " ", out: "Z D" },
    Rule { left: "#", matched: "s", right: "#", out: "Z" },
    Rule { left: "", matched: "said", right: "", out: "S EH D" },
    Rule { left: "^", matched: "sion", right: "", out: "SH AX N" },
    Rule { left: "", matched: "s", right: "s", out: "" },
    Rule { left: ".", matched: "s", right: " ", out: "Z" },
    Rule { left: "#:.e", matched: "s", right: " ", out: "Z" },
    Rule { left: "#:^##", matched: "s", right: " ", out: "Z" },
    Rule { left: "#:^#", matched: "s", right: " ", out: "S" },
    Rule { left: "u", matched: "s", right: " ", out: "S" },
    Rule { left: " :#", matched: "s", right: " ", out: "Z" },
    Rule { left: " ", matched: "sch", right: "", out: "S K" },
    Rule { left: "", matched: "s", right: "c+", out: "" },
    Rule { left: "#", matched: "sm", right: "", out: "Z AX M" },
    Rule { left: "#", matched: "sn", right: "'", out: "Z AX N" },
    Rule { left: "", matched: "s", right: "", out: "S" },
];
const RULES_T: &[Rule] = &[
    Rule { left: " ", matched: "the", right: " ", out: "DH AX" },
    Rule { left: "", matched: "to", right: " ", out: "T UW" },
    Rule { left: "", matched: "that", right: " ", out: "DH AE T" },
    Rule { left: " ", matched: "this", right: " ", out: "DH IH S" },
    Rule { left: " ", matched: "they", right: "", out: "DH EY" },
    Rule { left: " ", matched: "there", right: "", out: "DH EH R" },
    Rule { left: "", matched: "ther", right: "", out: "DH ER" },
    Rule { left: "", matched: "their", right: "", out: "DH EH R" },
    Rule { left: " ", matched: "than", right: " ", out: "DH AE N" },
    Rule { left: " ", matched: "them", right: " ", out: "DH EH M" },
    Rule { left: "", matched: "these", right: " ", out: "DH IY Z" },
    Rule { left: " ", matched: "then", right: "", out: "DH EH N" },
    Rule { left: "", matched: "through", right: "", out: "TH R UW" },
    Rule { left: "", matched: "those", right: "", out: "DH OW Z" },
    Rule { left: "", matched: "though", right: " ", out: "DH OW" },
    Rule { left: " ", matched: "thus", right: "", out: "DH AH S" },
    Rule { left: "", matched: "th", right: "", out: "TH" },
    Rule { left: "#:", matched: "ted", right: " ", out: "T IH D" },
    Rule { left: "s", matched: "ti", right: "#n", out: "CH" },
    Rule { left: "", matched: "ti", right: "o", out: "SH" },
    Rule { left: "", matched: "ti", right: "a", out: "SH" },
    Rule { left: "", matched: "tien", right: "", out: "SH AX N" },
    Rule { left: "", matched: "tur", right: "#", out: "CH ER" },
    Rule { left: "", matched: "tu", right: "a", out: "CH UW" },
    Rule { left: " ", matched: "two", right: "", out: "T UW" },
    Rule { left: "", matched: "tt", right: "", out: "T" },
    Rule { left: "", matched: "t", right: "", out: "T" },
];
const RULES_U: &[Rule] = &[
    Rule { left: " ", matched: "un", right: "i", out: "Y UW N" },
    Rule { left: " ", matched: "un", right: "", out: "AH N" },
    Rule { left: " ", matched: "upon", right: "", out: "AX P AO N" },
    Rule { left: "@", matched: "ur", right: "#", out: "UH R" },
    Rule { left: "", matched: "ur", right: "#", out: "Y UH R" },
    Rule { left: "", matched: "ur", right: "", out: "ER" },
    Rule { left: "", matched: "u", right: "^ ", out: "AH" },
    Rule { left: "", matched: "u", right: "^^", out: "AH" },
    Rule { left: "", matched: "uy", right: "", out: "AY" },
    Rule { left: " g", matched: "u", right: "#", out: "" },
    Rule { left: "g", matched: "u", right: "%", out: "" },
    Rule { left: "g", matched: "u", right: "#", out: "W" },
    Rule { left: "#n", matched: "u", right: "", out: "Y UW" },
    Rule { left: "@", matched: "u", right: "", out: "UW" },
    Rule { left: "", matched: "u", right: "", out: "Y UW" },
];
const RULES_V: &[Rule] = &[
    Rule { left: "", matched: "view", right: "", out: "V Y UW" },
    Rule { left: "", matched: "v", right: "", out: "V" },
];
const RULES_W: &[Rule] = &[
    Rule { left: " ", matched: "were", right: "", out: "W ER" },
    Rule { left: "", matched: "wa", right: "s", out: "W AA" },
    Rule { left: "", matched: "wa", right: "t", out: "W AA" },
    Rule { left: "", matched: "where", right: "", out: "W EH R" },
    Rule { left: "", matched: "what", right: "", out: "W AA T" },
    Rule { left: "", matched: "whol", right: "", out: "HH OW L" },
    Rule { left: "", matched: "who", right: "", out: "HH UW" },
    Rule { left: "", matched: "wh", right: "", out: "W" },
    Rule { left: "", matched: "war", right: "", out: "W AO R" },
    Rule { left: "", matched: "wor", right: "^", out: "W ER" },
    Rule { left: "", matched: "wr", right: "", out: "R" },
    Rule { left: "", matched: "w", right: "", out: "W" },
];
const RULES_X: &[Rule] = &[
    Rule { left: " ", matched: "x", right: "", out: "Z" },
    Rule { left: "", matched: "x", right: "", out: "K S" },
];
const RULES_Y: &[Rule] = &[
    Rule { left: "", matched: "young", right: "", out: "Y AH NG" },
    Rule { left: " ", matched: "you", right: "", out: "Y UW" },
    Rule { left: " ", matched: "yes", right: "", out: "Y EH S" },
    Rule { left: " ", matched: "y", right: "", out: "Y" },
    Rule { left: "#:^", matched: "y", right: " ", out: "IY" },
    Rule { left: "#:^", matched: "y", right: "i", out: "IY" },
    Rule { left: " :", matched: "y", right: " ", out: "AY" },
    Rule { left: " :", matched: "y", right: "#", out: "AY" },
    Rule { left: " :", matched: "y", right: "^+:#", out: "IH" },
    Rule { left: " :", matched: "y", right: "^#", out: "AY" },
    Rule { left: "", matched: "y", right: "", out: "IH" },
];
const RULES_Z: &[Rule] = &[
    Rule { left: "", matched: "zz", right: "", out: "Z" },
    Rule { left: "", matched: "z", right: "", out: "Z" },
];
const RULE_TABLE: &[&[Rule]] = &[RULES_A, RULES_B, RULES_C, RULES_D, RULES_E, RULES_F, RULES_G, RULES_H, RULES_I, RULES_J, RULES_K, RULES_L, RULES_M, RULES_N, RULES_O, RULES_P, RULES_Q, RULES_R, RULES_S, RULES_T, RULES_U, RULES_V, RULES_W, RULES_X, RULES_Y, RULES_Z];


fn is_vowel(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}
fn is_letter(c: u8) -> bool {
    c.is_ascii_lowercase()
}
fn is_consonant(c: u8) -> bool {
    is_letter(c) && !is_vowel(c)
}
fn is_voiced(c: u8) -> bool {
    c != 0 && b"bdgjlmnrvwz".contains(&c)
}
fn is_front(c: u8) -> bool {
    matches!(c, b'e' | b'i' | b'y')
}

fn at(w: &[u8], pos: usize) -> u8 {
    if pos < w.len() { w[pos] } else { b' ' }
}
fn starts_with_at(w: &[u8], pos: usize, s: &str) -> bool {
    w.len() >= pos + s.len() && &w[pos..pos + s.len()] == s.as_bytes()
}

/// Matches the right context `ctx` at `w[pos..]`; `w` is padded with spaces on both sides.
fn match_right(w: &[u8], mut pos: usize, ctx: &str) -> bool {
    for c in ctx.bytes() {
        let a = at(w, pos);
        match c {
            b'#' => {
                if !is_vowel(a) {
                    return false;
                }
                while pos < w.len() && is_vowel(w[pos]) {
                    pos += 1;
                }
            }
            b':' => {
                while pos < w.len() && is_consonant(w[pos]) {
                    pos += 1;
                }
            }
            b'^' => {
                if !is_consonant(a) {
                    return false;
                }
                pos += 1;
            }
            b'.' => {
                if !is_voiced(a) {
                    return false;
                }
                pos += 1;
            }
            b'+' => {
                if !is_front(a) {
                    return false;
                }
                pos += 1;
            }
            b'&' => {
                if pos + 1 < w.len() && (starts_with_at(w, pos, "ch") || starts_with_at(w, pos, "sh")) {
                    pos += 2;
                    continue;
                }
                if a == 0 || !b"scgzxj".contains(&a) {
                    return false;
                }
                pos += 1;
            }
            b'@' => {
                if pos + 1 < w.len()
                    && (starts_with_at(w, pos, "th") || starts_with_at(w, pos, "ch") || starts_with_at(w, pos, "sh"))
                {
                    pos += 2;
                    continue;
                }
                if a == 0 || !b"tsrdlznj".contains(&a) {
                    return false;
                }
                pos += 1;
            }
            b'%' => {
                // er, e, es, ed, ing, ely (then the end of the word)
                let mut ok = false;
                for s in ["ing", "ely", "er", "es", "ed", "e"] {
                    if starts_with_at(w, pos, s) && (pos + s.len() >= w.len() || !is_letter(w[pos + s.len()])) {
                        pos += s.len();
                        ok = true;
                        break;
                    }
                }
                if !ok {
                    return false;
                }
            }
            b' ' => {
                if is_letter(a) || a == b'\'' {
                    return false;
                }
                pos += 1;
            }
            _ => {
                if a != c {
                    return false;
                }
                pos += 1;
            }
        }
    }
    true
}

/// Matches the left context `ctx` ending just before `w[pos]` (read right to left).
fn match_left(w: &[u8], pos: i64, ctx: &str) -> bool {
    let mut p: i64 = pos - 1;
    for &c in ctx.as_bytes().iter().rev() {
        let a = if p >= 0 { at(w, p as usize) } else { b' ' };
        match c {
            b'#' => {
                if !is_vowel(a) {
                    return false;
                }
                while p >= 0 && is_vowel(w[p as usize]) {
                    p -= 1;
                }
            }
            b':' => {
                while p >= 0 && is_consonant(w[p as usize]) {
                    p -= 1;
                }
            }
            b'^' => {
                if !is_consonant(a) {
                    return false;
                }
                p -= 1;
            }
            b'.' => {
                if !is_voiced(a) {
                    return false;
                }
                p -= 1;
            }
            b'+' => {
                if !is_front(a) {
                    return false;
                }
                p -= 1;
            }
            b'&' => {
                if p >= 1 && (starts_with_at(w, (p - 1) as usize, "ch") || starts_with_at(w, (p - 1) as usize, "sh")) {
                    p -= 2;
                    continue;
                }
                if a == 0 || !b"scgzxj".contains(&a) {
                    return false;
                }
                p -= 1;
            }
            b'@' => {
                if p >= 1
                    && (starts_with_at(w, (p - 1) as usize, "th")
                        || starts_with_at(w, (p - 1) as usize, "ch")
                        || starts_with_at(w, (p - 1) as usize, "sh"))
                {
                    p -= 2;
                    continue;
                }
                if a == 0 || !b"tsrdlznj".contains(&a) {
                    return false;
                }
                p -= 1;
            }
            b' ' => {
                if is_letter(a) || a == b'\'' {
                    return false;
                }
                p -= 1;
            }
            _ => {
                if a != c {
                    return false;
                }
                p -= 1;
            }
        }
    }
    true
}

fn is_vowel_phoneme(p: &str) -> bool {
    matches!(p, "IY" | "IH" | "EY" | "EH" | "AE" | "AA" | "AO" | "OW" | "UH" | "UW" | "AH" | "AX" | "ER" | "AY" | "AW" | "OY")
}

/// Puts the stress mark on the first full vowel (not AX), or the first vowel at all.
fn add_stress(phonemes: &str) -> String {
    if phonemes.contains('1') {
        return phonemes.to_string();
    }
    let list: Vec<&str> = phonemes.split(' ').filter(|s| !s.is_empty()).collect();
    let mut pick: Option<usize> = None;
    for (i, p) in list.iter().enumerate() {
        if pick.is_none() && is_vowel_phoneme(p) && *p != "AX" {
            pick = Some(i);
        }
    }
    if pick.is_none() {
        for (i, p) in list.iter().enumerate() {
            if pick.is_none() && is_vowel_phoneme(p) {
                pick = Some(i);
            }
        }
    }
    let mut out = String::new();
    for (i, p) in list.iter().enumerate() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(p);
        if pick == Some(i) {
            out.push('1');
        }
    }
    out
}

/// One word (lower-case letters and "'") to phonemes.
fn word_to_phonemes(word: &str) -> String {
    for (w, p) in DICTIONARY {
        if *w == word {
            return p.to_string();
        }
    }
    let mut w = String::with_capacity(word.len() + 2);
    w.push(' ');
    w.push_str(word);
    w.push(' ');
    let wb = w.as_bytes();
    let mut out = String::new();
    let mut pos = 1usize;
    while pos + 1 < wb.len() {
        let c = wb[pos];
        if !is_letter(c) {
            pos += 1;
            continue;
        }
        let mut matched = false;
        for r in RULE_TABLE[(c - b'a') as usize] {
            let n = r.matched.len();
            if !starts_with_at(wb, pos, r.matched) {
                continue;
            }
            if !match_left(wb, pos as i64, r.left) || !match_right(wb, pos + n, r.right) {
                continue;
            }
            if !r.out.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(r.out);
            }
            pos += n;
            matched = true;
            break;
        }
        if !matched {
            pos += 1;
        }
    }
    // function words stay unstressed
    if matches!(word, "a" | "the" | "of" | "to" | "an" | "and") {
        return out;
    }
    add_stress(&out)
}

/// A single letter said as its name ("b" -> "B IY1"), for spelled-out letters.
fn letter_name(c: u8) -> &'static str {
    const NAMES: &[&str] = &[
        "EY1", "B IY1", "S IY1", "D IY1", "IY1", "EH1 F", "JH IY1", "EY1 CH", "AY1", "JH EY1", "K EY1", "EH1 L",
        "EH1 M", "EH1 N", "OW1", "P IY1", "K Y UW1", "AA1 R", "EH1 S", "T IY1", "Y UW1", "V IY1",
        "D AH1 B AX L Y UW", "EH1 K S", "W AY1", "Z IY1",
    ];
    if c.is_ascii_lowercase() {
        NAMES[(c - b'a') as usize]
    } else {
        ""
    }
}

/// Phonemes of a chunk of text as space-separated ARPAbet-like codes ("HH AX L OW"), "_" for a
/// pause, with a stress mark "1" after the stressed vowel of each content word.
pub fn to_phonemes(text: &str) -> String {
    // lower case; digits to words; anything else that is not a letter or "'" separates words;
    // ",.;:!?" pause
    let tb = text.as_bytes();
    let mut expanded = String::new();
    let mut i = 0usize;
    while i < tb.len() {
        let c = tb[i];
        if c.is_ascii_digit() {
            let mut v: i64 = 0;
            let mut j = i;
            while j < tb.len() && tb[j].is_ascii_digit() && j - i < 12 {
                v = v * 10 + (tb[j] - b'0') as i64;
                j += 1;
            }
            expanded.push(' ');
            expanded.push_str(&spell_number(v));
            expanded.push(' ');
            i = j;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'\'' {
            expanded.push(c.to_ascii_lowercase() as char);
        } else if matches!(c, b',' | b'.' | b';' | b':' | b'!' | b'?') {
            expanded.push_str(" _ ");
        } else if c == b'-' {
            expanded.push(' ');
        } else if c == b'=' {
            expanded.push_str(" equals ");
        } else if c == b'&' {
            expanded.push_str(" and ");
        } else {
            expanded.push(' ');
        }
        i += 1;
    }

    let mut out = String::new();
    for raw in expanded.split(' ') {
        // strip quotes around a word
        let word = raw.trim_matches('\'');
        let ph: String = if word == "_" {
            "_".to_string()
        } else if word.len() == 1 && word != "a" && word != "i" {
            letter_name(word.as_bytes()[0]).to_string()
        } else if !word.is_empty() {
            word_to_phonemes(word)
        } else {
            String::new()
        };
        if !ph.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&ph);
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    // speech168b_render_words_as_slices (the SpeechRules lines)
    #[test]
    fn numbers_are_spelled_out() {
        assert_eq!(spell_number(1999), "one thousand nine hundred ninety nine");
        assert_eq!(spell_number(10), "ten");
        assert_eq!(spell_number(0), "zero");
        assert_eq!(spell_number(7), "seven");
        assert_eq!(spell_number(42), "forty two");
        assert_eq!(spell_number(100), "one hundred");
        assert_eq!(spell_number(115), "one hundred fifteen");
        assert_eq!(spell_number(1000000), "one million");
        assert_eq!(spell_number(-3), "minus three");
    }

    #[test]
    fn dictionary_and_letter_to_sound_rules() {
        // the C++ check: a rule-derived word contains its vowel
        assert!(to_phonemes("cat").contains("AE"));
        assert_eq!(to_phonemes("cat"), "K AE1 T");
        // dictionary words come back as written in the table
        assert_eq!(to_phonemes("hello"), "HH AX L OW1");
        assert_eq!(to_phonemes("the"), "DH AX");
        assert_eq!(to_phonemes("i'm"), "AY1 M");
        assert_eq!(to_phonemes("don't"), "D OW1 N T");
        assert_eq!(to_phonemes("lynx"), "L IH1 NG K S");
        assert_eq!(to_phonemes("one"), "W AH1 N");
        // case and trailing punctuation: the pause "_" and quote stripping
        assert_eq!(to_phonemes("Hello,"), "HH AX L OW1 _");
        assert_eq!(to_phonemes("'cat'"), "K AE1 T");
        // a lone letter is said by name; "a" / "i" are words, not letter names
        assert_eq!(to_phonemes("b"), "B IY1");
        assert_eq!(to_phonemes("a"), "AX");
        assert_eq!(to_phonemes(""), "");
        assert_eq!(to_phonemes("   "), "");
    }
}
