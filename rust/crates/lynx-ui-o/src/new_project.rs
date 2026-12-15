//! Non-drawing logic of `src/ui/NewProjectDialog.cpp` / `.h`: the window's remembered settings, its template list
//! (FL's "Default", the built-in templates, the user's `.lynx` files and the two sample rows), the templates folder and
//! the names a template choice shows. The window, its widgets and their painting stay with the host.

use lynx_core::preferences::{decode_settings_path, encode_settings_path, parse_key_values};
use lynx_core_f::templates::{
    NewProjectSetup, TemplateChoice, TemplateChoiceKind, free_project_name, new_project_path, template_display_name,
};
use std::path::{Path, PathBuf};

/// The project file's extension (`engine/ProjectFile.h`).
pub const PROJECT_EXTENSION: &str = ".lynx";

/// What `new-project.txt` remembers of the window: whether File › New shows it, the folder, the author, the folder
/// switch, the default template (its text form) and the start-up project (its text form).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    pub show: bool,
    pub folder: String,
    pub author: String,
    pub own_folder: bool,
    pub default_template: String,
    pub startup_project: String,
}

impl Default for Remembered {
    fn default() -> Self {
        Self {
            show: true,
            folder: String::new(),
            author: String::new(),
            own_folder: true,
            default_template: String::new(),
            startup_project: String::new(),
        }
    }
}

/// `loadRemembered`: "key=value" lines, every absent key taking the default (show and the folder switch are on
/// unless saved as "0"; the folder is a settings path).
pub fn parse_remembered(text: &str) -> Remembered {
    let kv = parse_key_values(text);
    let get = |key: &str| kv.get(key).map(String::as_str).unwrap_or("");
    Remembered {
        show: get("show") != "0",
        folder: decode_settings_path(get("folder")),
        author: get("author").to_string(),
        own_folder: get("ownFolder") != "0",
        default_template: get("defaultTemplate").to_string(),
        startup_project: get("startupProject").to_string(),
    }
}

/// `saveRemembered`: the settings file's exact text. The default template and the start-up project are only written
/// when set, so an old file keeps reading the same after a save that did not touch them.
pub fn remembered_text(r: &Remembered) -> String {
    let mut text = format!(
        "show={}\nfolder={}\nauthor={}\nownFolder={}\n",
        i32::from(r.show),
        encode_settings_path(&r.folder),
        r.author,
        i32::from(r.own_folder)
    );
    if !r.default_template.is_empty() {
        text.push_str(&format!("defaultTemplate={}\n", r.default_template));
    }
    if !r.startup_project.is_empty() {
        text.push_str(&format!("startupProject={}\n", r.startup_project));
    }
    text
}

/// `userTemplatesFolder`: a chosen folder when its text is non-empty and absolute, else the default
/// (`<Documents>/LYNX/Templates`).
pub fn templates_folder(chosen: &str, default: &Path) -> PathBuf {
    let chosen = chosen.trim();
    if !chosen.is_empty() && Path::new(chosen).is_absolute() {
        PathBuf::from(chosen)
    } else {
        default.to_path_buf()
    }
}

/// What `setTemplatesFolder` writes: `None` deletes the settings file (the default folder).
pub fn templates_folder_text(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() { None } else { Some(path.to_string()) }
}

/// `templateFileOf`: the file of a user template choice, in the templates folder.
pub fn template_file_of(choice: &TemplateChoice, folder: &Path) -> Option<PathBuf> {
    (choice.kind == TemplateChoiceKind::User).then(|| folder.join(&choice.name))
}

/// `templateChoiceName`: what a choice is called in the window.
pub fn template_choice_name(choice: &TemplateChoice, tr: impl Fn(&str) -> String) -> String {
    match choice.kind {
        TemplateChoiceKind::BuiltIn => tr(&choice.name),
        TemplateChoiceKind::User => template_display_name(&choice.name),
        TemplateChoiceKind::LynxDefault => tr("Default"),
    }
}

/// The file name of a path, for either separator.
fn file_name(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn is_project_file(path: &str) -> bool {
    file_name(path).to_ascii_lowercase().ends_with(PROJECT_EXTENSION)
}

/// JUCE's `String::compareNatural` as the port uses it: digit runs by value, ASCII case folded, the shorter string
/// first, ties by the exact bytes.
pub fn compare_natural(a: &str, b: &str) -> i32 {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let digit = |c: u8| c.is_ascii_digit();
    let lower = |c: u8| c.to_ascii_lowercase();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if digit(a[i]) && digit(b[j]) {
            // digit runs by value: skip leading zeros, longer run = bigger number
            let (mut si, mut sj) = (i, j);
            while si < a.len() && a[si] == b'0' {
                si += 1;
            }
            while sj < b.len() && b[sj] == b'0' {
                sj += 1;
            }
            let (mut ei, mut ej) = (si, sj);
            while ei < a.len() && digit(a[ei]) {
                ei += 1;
            }
            while ej < b.len() && digit(b[ej]) {
                ej += 1;
            }
            if ei - si != ej - sj {
                return if ei - si < ej - sj { -1 } else { 1 };
            }
            for (x, y) in (si..ei).zip(sj..ej) {
                if a[x] != b[y] {
                    return if a[x] < b[y] { -1 } else { 1 };
                }
            }
            i = ei;
            j = ej;
            continue;
        }
        let (ca, cb) = (lower(a[i]), lower(b[j]));
        if ca != cb {
            return if ca < cb { -1 } else { 1 };
        }
        i += 1;
        j += 1;
    }
    if i < a.len() || j < b.len() {
        return if i < a.len() { 1 } else { -1 };
    }
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    }
}

/// The window's fields, as data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewProjectFields {
    pub name: String,
    /// "Save it there now": off leaves the project unsaved (`folder` empty).
    pub save_now: bool,
    /// Snapshot mode's fixed folder text, shown instead of `folder`.
    pub folder_text: String,
    pub folder: String,
    pub own_folder: bool,
    pub bpm: f64,
    pub beats_per_bar: i32,
    pub title: String,
    pub author: String,
    pub genre: String,
    pub url: String,
}

/// `NewProjectPanel::setup`: the fields trimmed into the setup the path and the project take.
pub fn setup(f: &NewProjectFields) -> NewProjectSetup {
    let mut s = NewProjectSetup {
        name: f.name.trim().to_string(),
        folder: if f.save_now {
            if f.folder_text.is_empty() { f.folder.clone() } else { f.folder_text.clone() }
        } else {
            String::new()
        },
        own_folder: f.own_folder,
        bpm: f.bpm,
        beats_per_bar: f.beats_per_bar,
        ..NewProjectSetup::default()
    };
    s.info.title = f.title.trim().to_string();
    s.info.author = f.author.trim().to_string();
    s.info.genre = f.genre.trim().to_string();
    s.info.url = f.url.trim().to_string();
    s
}

/// `nameBase`: the user's own name, or empty while the name is still the filled-in one.
pub fn name_base(name: &str, auto_name: &str) -> String {
    if name.trim() == auto_name { String::new() } else { name.trim().to_string() }
}

/// The filled-in name for a folder: FL's "Project_N", never clashing with a folder or file already there.
pub fn auto_name(folder: &str, own_folder: bool, extension: &str) -> String {
    free_project_name(folder, "", own_folder, extension)
}

/// `refreshAutoName`: a name the user typed stays; the filled-in one follows the folder. Returns whether `name`
/// changed.
pub fn refresh_auto_name(name: &mut String, auto_name: &mut String, next: &str) -> bool {
    if !auto_name.is_empty() && name.trim() != auto_name {
        return false; // (the user's own name)
    }
    *auto_name = next.to_string();
    *name = next.to_string();
    true
}

/// `updatePath`'s note under the folder: the path the project will take (with the platform separator), or that it is
/// not saved until File › Save.
pub fn path_note(s: &NewProjectSetup, base: &str, separator: char, tr: impl Fn(&str) -> String) -> String {
    let mut shown = s.clone();
    shown.name = free_project_name(&shown.folder, base, shown.own_folder, PROJECT_EXTENSION);
    let path = new_project_path(&shown, PROJECT_EXTENSION);
    if path.is_empty() {
        tr("Not saved until you choose File › Save")
    } else {
        path.replace('/', &separator.to_string())
    }
}

/// The row the list picks on open: the remembered default template when it is in the list, else the first row.
pub fn template_row(items: &[TemplateItem], default_choice: &TemplateChoice, builtin_names: &[String]) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let mut row = 0;
    for (i, item) in items.iter().enumerate() {
        if &item.choice(builtin_names) == default_choice {
            row = i;
        }
    }
    Some(row)
}

/// One row of the template list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateItem {
    /// The name shown.
    pub name: String,
    pub description: String,
    /// -1 = LYNX's default song, 0.. = a built-in template, -2 = a user file.
    pub built_in: i32,
    pub file: Option<PathBuf>,
}

impl TemplateItem {
    /// `TemplateItem::choice`: the choice this row stands for (a sample row stands for a file named after it).
    pub fn choice(&self, builtin_names: &[String]) -> TemplateChoice {
        if self.built_in >= 0 {
            TemplateChoice {
                kind: TemplateChoiceKind::BuiltIn,
                name: builtin_names.get(self.built_in as usize).cloned().unwrap_or_default(),
            }
        } else if self.built_in == -2 {
            let name = match &self.file {
                Some(file) => file_name(&file.to_string_lossy()).to_string(),
                None => format!("{}{}", self.name, PROJECT_EXTENSION),
            };
            TemplateChoice { kind: TemplateChoiceKind::User, name }
        } else {
            TemplateChoice::default()
        }
    }
}

/// `templateItems`: the Default row, the built-in templates (the first four with their descriptions), then either the
// two sample rows or the user's `.lynx` files, sorted naturally by name.
pub fn template_items(
    sample: bool,
    builtin_names: &[String],
    user_files: &[PathBuf],
    tr: impl Fn(&str) -> String,
) -> Vec<TemplateItem> {
    let mut items = vec![TemplateItem {
        name: tr("Default"),
        description: tr("Drums and a synth on the first inserts, a limiter on Master"),
        built_in: -1,
        file: None,
    }];
    const DESCRIPTIONS: [&str; 4] = [
        "Nothing in the patterns",
        "A four-on-the-floor beat to start from",
        "140 BPM, fast hats and an 808 with glide",
        "124 BPM house groove with bass",
    ];
    for (i, name) in builtin_names.iter().enumerate() {
        let description = if i < DESCRIPTIONS.len() { tr(DESCRIPTIONS[i]) } else { String::new() };
        items.push(TemplateItem { name: tr(name), description, built_in: i as i32, file: None });
    }

    if sample {
        for name in ["Night Drive kit", "Vocal session"] {
            items.push(TemplateItem { name: name.to_string(), description: tr("Your template"), built_in: -2, file: None });
        }
        return items;
    }

    for file in user_files.iter().filter(|f| is_project_file(&f.to_string_lossy())) {
        let name = template_display_name(&file_name(&file.to_string_lossy()));
        items.push(TemplateItem { name, description: tr("Your template"), built_in: -2, file: Some(file.clone()) });
    }
    let first_user = 1 + builtin_names.len();
    items[first_user..].sort_by(|a, b| match compare_natural(&a.name, &b.name) {
        c if c < 0 => std::cmp::Ordering::Less,
        c if c > 0 => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    });
    items
}

/// `availableTemplates`: LYNX's default, every built-in template, then the user's `.lynx` files sorted naturally.
pub fn available_templates(builtin_names: &[String], user_files: &[PathBuf]) -> Vec<TemplateChoice> {
    let mut out = vec![TemplateChoice::default()];
    for name in builtin_names {
        out.push(TemplateChoice { kind: TemplateChoiceKind::BuiltIn, name: name.clone() });
    }
    let mut files: Vec<&PathBuf> = user_files.iter().filter(|f| is_project_file(&f.to_string_lossy())).collect();
    files.sort_by(|a, b| {
        let (a_text, b_text) = (a.to_string_lossy(), b.to_string_lossy());
        let (a, b) = (file_name(&a_text), file_name(&b_text));
        match compare_natural(a, b) {
            c if c < 0 => std::cmp::Ordering::Less,
            c if c > 0 => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        }
    });
    for file in files {
        out.push(TemplateChoice { kind: TemplateChoiceKind::User, name: file_name(&file.to_string_lossy()).to_string() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        vec!["Empty".to_string(), "Basic beat".to_string(), "Trap".to_string(), "House".to_string()]
    }

    #[test]
    fn remembered_defaults_and_round_trip() {
        // no file yet: the window shows, the folder switch is on, everything else empty
        assert_eq!(parse_remembered(""), Remembered::default());
        let r = Remembered {
            show: false,
            folder: "C:/Music/My projects".into(),
            author: "Me".into(),
            own_folder: false,
            default_template: "builtin:House".into(),
            startup_project: "last".into(),
        };
        assert_eq!(parse_remembered(&remembered_text(&r)), r);
        // the exact file text: the two optional lines only when set
        assert_eq!(
            remembered_text(&r),
            "show=0\nfolder=C:/Music/My projects\nauthor=Me\nownFolder=0\ndefaultTemplate=builtin:House\nstartupProject=last\n"
        );
        let plain = Remembered::default();
        assert_eq!(remembered_text(&plain), "show=1\nfolder=\nauthor=\nownFolder=1\n");
        // "0" is off, anything else (and an absent key) is on
        assert!(parse_remembered("show=1\nownFolder=yes").show);
        assert!(parse_remembered("show=1\nownFolder=yes").own_folder);
        assert!(!parse_remembered("show=0\nownFolder=0").show);
        // a folder ending in a space keeps it through the settings path
        let spaced = Remembered { folder: "C:/Music/My projects ".into(), ..Remembered::default() };
        assert_eq!(parse_remembered(&remembered_text(&spaced)).folder, spaced.folder);
    }

    #[test]
    fn template_rows_and_sample_rows() {
        let tr = |s: &str| s.to_string();
        let items = template_items(false, &names(), &[], tr);
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].name, "Default");
        assert_eq!(items[0].built_in, -1);
        assert_eq!(items[1].name, "Empty");
        assert_eq!(items[1].description, "Nothing in the patterns");
        assert_eq!(items[4].description, "124 BPM house groove with bass");
        // the sample mode of the shots: two fixed user rows, no files
        let sample = template_items(true, &names(), &[PathBuf::from("/t/ignored.lynx")], |s| s.to_string());
        assert_eq!(sample.len(), 7);
        assert_eq!(sample[5].name, "Night Drive kit");
        assert_eq!(sample[6].name, "Vocal session");
        assert!(sample[5].file.is_none());
        // choice(): built-ins use the real (untranslated) names, the default row LYNX's default, a sample row its name
        let house = &items[4];
        assert_eq!(house.choice(&names()), TemplateChoice { kind: TemplateChoiceKind::BuiltIn, name: "House".into() });
        assert!(items[0].choice(&names()).is_lynx_default());
        assert_eq!(sample[5].choice(&names()), TemplateChoice { kind: TemplateChoiceKind::User, name: "Night Drive kit.lynx".into() });
    }

    #[test]
    fn user_templates_are_filtered_and_sorted_naturally() {
        let files = vec![
            PathBuf::from("/t/Template 10.lynx"),
            PathBuf::from("/t/Template 2.lynx"),
            PathBuf::from("/t/notes.txt"),
            PathBuf::from("/t/Bass.lynx"),
        ];
        let items = template_items(false, &names(), &files, |s| s.to_string());
        assert_eq!(items.len(), 5 + 3);
        let user: Vec<&str> = items[5..].iter().map(|i| i.name.as_str()).collect();
        assert_eq!(user, ["Bass", "Template 2", "Template 10"]);
        assert_eq!(items[5].description, "Your template");
        // availableTemplates: the default, the built-ins in order, then the files by file name
        let choices = available_templates(&names(), &files);
        assert!(choices[0].is_lynx_default());
        assert_eq!(choices[1].name, "Empty");
        let users: Vec<&str> = choices[5..].iter().map(|c| c.name.as_str()).collect();
        assert_eq!(users, ["Bass.lynx", "Template 2.lynx", "Template 10.lynx"]);
        assert!(choices[5..].iter().all(|c| c.kind == TemplateChoiceKind::User));
    }

    #[test]
    fn choice_names_and_files() {
        let tr = |s: &str| format!("<{s}>");
        assert_eq!(template_choice_name(&TemplateChoice::default(), tr), "<Default>");
        assert_eq!(
            template_choice_name(&TemplateChoice { kind: TemplateChoiceKind::BuiltIn, name: "House".into() }, tr),
            "<House>"
        );
        assert_eq!(
            template_choice_name(&TemplateChoice { kind: TemplateChoiceKind::User, name: "Vocal chain.lynx".into() }, tr),
            "Vocal chain"
        );
        let folder = Path::new("/home/me/LYNX/Templates");
        assert_eq!(
            template_file_of(&TemplateChoice { kind: TemplateChoiceKind::User, name: "Mine.lynx".into() }, folder),
            Some(folder.join("Mine.lynx"))
        );
        assert_eq!(template_file_of(&TemplateChoice::default(), folder), None);
    }

    #[test]
    fn templates_folder_is_chosen_only_when_absolute() {
        let default = Path::new("/home/me/LYNX/Templates");
        assert_eq!(templates_folder("", default), default);
        assert_eq!(templates_folder("  ", default), default);
        assert_eq!(templates_folder("relative/folder", default), default);
        assert_eq!(templates_folder(" /mine ", default), PathBuf::from("/mine"));
        assert_eq!(templates_folder_text(" /mine "), Some("/mine".into()));
        assert_eq!(templates_folder_text("  "), None);
    }

    #[test]
    fn fields_make_the_setup_and_the_path_note() {
        let mut f = NewProjectFields {
            name: "  Night Drive ".into(),
            save_now: true,
            folder: "/home/me/LYNX Projects".into(),
            own_folder: true,
            bpm: 900.0,
            beats_per_bar: 7,
            title: " T ".into(),
            author: " Me ".into(),
            genre: " Synthwave ".into(),
            url: " https://x ".into(),
            ..Default::default()
        };
        let s = setup(&f);
        assert_eq!(s.name, "Night Drive");
        assert_eq!(s.folder, "/home/me/LYNX Projects");
        assert_eq!(s.bpm, 900.0);
        assert_eq!(s.beats_per_bar, 7);
        assert_eq!(s.info.author, "Me");
        assert_eq!(s.info.title, "T");
        assert_eq!(s.info.genre, "Synthwave");
        assert_eq!(s.info.url, "https://x");
        // Save it there now off: the project opens unsaved
        f.save_now = false;
        assert!(setup(&f).folder.is_empty());
        // the snapshot mode's fixed folder text wins over the folder
        f.save_now = true;
        f.folder_text = "C:/shots".into();
        assert_eq!(setup(&f).folder, "C:/shots");

        // the note: the project's path with the platform separator, or the unsaved message
        let s = setup(&f);
        assert_eq!(path_note(&s, "Night Drive", '\\', |x| x.to_string()), "C:\\shots\\Night Drive\\Night Drive.lynx");
        let mut unsaved = s.clone();
        unsaved.folder.clear();
        assert_eq!(path_note(&unsaved, "", '/', |x| format!("<{x}>")), "<Not saved until you choose File › Save>");
    }

    #[test]
    fn the_filled_in_name_follows_the_folder_until_typed() {
        assert_eq!(name_base("Project_1", "Project_1"), "");
        assert_eq!(name_base(" Mine ", "Project_1"), "Mine");
        let (mut name, mut auto) = ("Project_1".to_string(), "Project_1".to_string());
        assert!(refresh_auto_name(&mut name, &mut auto, "Project_2"));
        assert_eq!((name.as_str(), auto.as_str()), ("Project_2", "Project_2"));
        name = "Mine".into();
        assert!(!refresh_auto_name(&mut name, &mut auto, "Project_3"));
        assert_eq!((name.as_str(), auto.as_str()), ("Mine", "Project_2"));
        // the first name of an empty folder
        let dir = std::env::temp_dir().join(format!("lynx-ui-o-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(auto_name(&dir.to_string_lossy(), true, ".lynx"), "Project_1");
        std::fs::create_dir_all(dir.join("Project_1")).unwrap();
        assert_eq!(auto_name(&dir.to_string_lossy(), true, ".lynx"), "Project_2");
        assert_eq!(auto_name("", true, ".lynx"), "Project_1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_template_is_the_row_picked_first() {
        let tr = |s: &str| s.to_string();
        let items = template_items(false, &names(), &[], tr);
        let default = TemplateChoice { kind: TemplateChoiceKind::BuiltIn, name: "Trap".into() };
        assert_eq!(template_row(&items, &default, &names()), Some(3));
        // not in the list: the first row
        assert_eq!(template_row(&items, &TemplateChoice { kind: TemplateChoiceKind::User, name: "Gone.lynx".into() }, &names()), Some(0));
        assert_eq!(template_row(&[], &default, &names()), None);
    }

    #[test]
    fn natural_order() {
        assert!(compare_natural("Template 2", "Template 10") < 0);
        assert_eq!(compare_natural("Template 2", "Template 2"), 0);
        assert!(compare_natural("bass", "Bass") > 0); // case folded, ties by the exact bytes
        assert!(compare_natural("Default", "Default (pad)") < 0);
        assert!(compare_natural("a02", "a2") < 0); // equal values, then the bytes
    }
}
