//! FL's path variables and case-insensitive lookup on POSIX file systems. Port of the
//! corresponding part of `src/core/FlpImport.cpp`.

#[derive(Clone, Debug, Default)]
pub struct FlPathRoots {
    pub factory_data: String,   // %FLStudioFactoryData%
    pub data: String,           // %FLStudioData%
    pub user_data: String,      // %FLStudioUserData%
    pub shared_data: String,    // %ILSharedData%
    pub downloads_data: String, // %FLStudioDownloadsData%
    pub home: String,           // this user's profile
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

// `path` with its letter case as on disk (POSIX file systems), or unchanged.
pub fn existing_path_ignoring_case(path: &str) -> String {
    use std::path::Path;
    if path.is_empty() || !path.starts_with('/') || Path::new(path).exists() {
        return path.to_string();
    }
    let mut current = std::path::PathBuf::from("/");
    let relative = path.trim_start_matches('/');
    for part in relative.split('/') {
        if part.is_empty() {
            continue;
        }
        let candidate = current.join(part);
        if candidate.exists() {
            current = candidate;
            continue;
        }
        let wanted = part.to_lowercase();
        let mut found = false;
        if let Ok(entries) = std::fs::read_dir(&current) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().to_lowercase() == wanted {
                    current = entry.path();
                    found = true;
                    break;
                }
            }
        }
        if !found {
            return path.to_string();
        }
    }
    current.to_string_lossy().into_owned()
}

pub fn resolve_fl_path(fl_path: &str, roots: &FlPathRoots) -> String {
    let variables: [(&str, &String); 5] = [
        ("%FLStudioFactoryData%", &roots.factory_data),
        ("%FLStudioUserData%", &roots.user_data),
        ("%FLStudioData%", &roots.data),
        ("%FLStudioDownloadsData%", &roots.downloads_data),
        ("%ILSharedData%", &roots.shared_data),
    ];
    for (name, root) in variables {
        if let Some(after) = fl_path.strip_prefix(name) {
            if root.is_empty() {
                return String::new();
            }
            let mut rest = after.to_string();
            let root_end = root.chars().last().unwrap_or('\0');
            if !rest.is_empty() && !is_separator(rest.chars().next().unwrap()) && !is_separator(root_end) {
                rest.insert(0, '\\'); // %ILSharedData% is the folder with its trailing separator
            } else if !rest.is_empty() && is_separator(rest.chars().next().unwrap()) && is_separator(root_end) {
                rest.remove(0);
            }
            let mut path = format!("{root}{rest}");
            if root.starts_with('/') {
                path = path.replace('\\', "/");
                path = existing_path_ignoring_case(&path);
            }
            return path;
        }
    }
    fl_path.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_variables() {
        let roots = FlPathRoots {
            factory_data: "C:\\FL".into(),
            data: "C:\\FL\\Data".into(),
            ..Default::default()
        };
        assert_eq!(resolve_fl_path("%FLStudioData%\\Packs\\a.wav", &roots), "C:\\FL\\Data\\Packs\\a.wav");
        assert_eq!(resolve_fl_path("%FLStudioFactoryData%\\a.wav", &roots), "C:\\FL\\a.wav");
        assert_eq!(resolve_fl_path("plain.wav", &roots), "plain.wav");
        assert_eq!(resolve_fl_path("%FLStudioUserData%\\a.wav", &roots), "");
    }

    #[test]
    fn shared_data_has_trailing_separator() {
        let roots = FlPathRoots { shared_data: "C:\\IL\\".into(), ..Default::default() };
        assert_eq!(resolve_fl_path("%ILSharedData%Kicks\\a.wav", &roots), "C:\\IL\\Kicks\\a.wav");
        assert_eq!(resolve_fl_path("%ILSharedData%\\Kicks\\a.wav", &roots), "C:\\IL\\Kicks\\a.wav");
    }
}
