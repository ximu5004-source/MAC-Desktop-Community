use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 16;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: String,
}

/// Finds programs exposed through the per-user and common Start Menu folders.
pub fn discover() -> Vec<Entry> {
    let mut roots = Vec::new();

    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    if let Some(program_data) = std::env::var_os("ProgramData") {
        roots.push(
            PathBuf::from(program_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    scan_roots(&roots)
}

/// Matches all query tokens against name tokens, ignoring letter case. If that
/// doesn't match, it compares compact alphanumeric forms to support names and
/// queries whose spacing or punctuation differs.
pub fn matches_query(name: &str, query: &str) -> bool {
    Query::new(query).matches(name)
}

pub(crate) struct Query {
    terms: Vec<String>,
    compact: String,
}
impl Query {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            terms: tokens(text).map(str::to_lowercase).collect(),
            compact: compact(text),
        }
    }
    pub(crate) fn matches(&self, name: &str) -> bool {
        if self.terms.is_empty() {
            return false;
        }
        let lower = name.to_lowercase();
        // Every term is alphanumeric. A substring containing only those
        // characters cannot cross a token boundary.
        self.terms.iter().all(|term| lower.contains(term))
            || (name.chars().any(|c| !c.is_alphanumeric()) && compact(name).contains(&self.compact))
    }
}

fn tokens(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
}

fn compact(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn scan_roots(roots: &[PathBuf]) -> Vec<Entry> {
    let mut entries = BTreeMap::<String, Entry>::new();
    let mut visited_roots = BTreeMap::<String, ()>::new();

    for root in roots {
        let root_key = path_key(root);
        if visited_roots.insert(root_key, ()).is_none() {
            scan_directory(root, 0, &mut entries);
        }
    }

    let mut found: Vec<Entry> = entries.into_values().collect();
    found.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| path_key(Path::new(&left.path)).cmp(&path_key(Path::new(&right.path))))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.path.cmp(&right.path))
    });
    found
}

fn scan_directory(directory: &Path, depth: usize, entries: &mut BTreeMap<String, Entry>) {
    if depth > MAX_DEPTH {
        return;
    }

    let Ok(metadata) = fs::symlink_metadata(directory) else {
        return;
    };
    if is_reparse_point(&metadata) || !metadata.is_dir() {
        return;
    }

    let Ok(children) = fs::read_dir(directory) else {
        return;
    };

    for child in children.flatten() {
        let path = child.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_point(&metadata) {
            continue;
        }

        if metadata.is_dir() {
            if depth < MAX_DEPTH {
                scan_directory(&path, depth + 1, entries);
            }
            continue;
        }

        if !metadata.is_file() || !is_program_file(&path) {
            continue;
        }

        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        let name = stem.trim();
        if name.is_empty() {
            continue;
        }

        let path_string = path.to_string_lossy().into_owned();
        entries.entry(path_key(&path)).or_insert_with(|| Entry {
            name: name.to_owned(),
            path: path_string,
        });
    }
}

fn is_program_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("lnk")
                || extension.eq_ignore_ascii_case("url")
                || extension.eq_ignore_ascii_case("exe")
        })
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn is_reparse_point(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    #[cfg(not(windows))]
    {
        let _ = FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_type().is_symlink()
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, MAX_DEPTH, matches_query, scan_roots};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "mac-desktop-catalog-{}-{}",
                std::process::id(),
                NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture directory");
        }
        fs::write(path, []).expect("create fixture file");
    }

    #[test]
    fn matches_case_insensitive_tokens_and_compact_names() {
        assert!(matches_query("Google Chrome", "goo chr"));
        assert!(matches_query("Visual Studio Code", "visualstudiocode"));
        assert!(matches_query("VisualStudioCode", "studio code"));
        assert!(!matches_query("Visual Studio Code", "visual rust"));
        assert!(!matches_query("Visual Studio Code", "..."));
    }

    #[test]
    fn scans_supported_files_recursively_and_sorts_deduplicated_paths() {
        let temp = TempDir::new();
        let root = temp.path().join("Programs");
        touch(&root.join("Top Level.lnk"));
        touch(&root.join("Browser.url"));
        touch(&root.join("Nested").join("Tool.EXE"));
        touch(&root.join("Nested").join("ignore.txt"));

        let results = scan_roots(&[root.clone(), root]);
        let names: Vec<&str> = results.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["Browser", "Tool", "Top Level"]);
        assert!(
            results
                .iter()
                .all(|entry| entry.path.ends_with(if entry.name == "Tool" {
                    "Tool.EXE"
                } else if entry.name == "Browser" {
                    "Browser.url"
                } else {
                    "Top Level.lnk"
                }))
        );
        assert_eq!(results.len(), 3);
    }

    #[test]
    fn does_not_recurse_beyond_the_depth_limit() {
        let temp = TempDir::new();
        let root = temp.path().join("Programs");
        let mut deep = root.clone();
        for _ in 0..=MAX_DEPTH {
            deep.push("d");
        }
        touch(&deep.join("Hidden.exe"));

        let results = scan_roots(&[root]);
        assert!(results.is_empty());
    }

    #[test]
    fn skips_directory_symlinks_when_the_platform_allows_creating_them() {
        let temp = TempDir::new();
        let root = temp.path().join("Programs");
        let outside = temp.path().join("Outside");
        fs::create_dir_all(&root).expect("create programs directory");
        touch(&outside.join("Linked.exe"));
        let link = root.join("Linked Folder");

        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_dir(&outside, &link);
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(&outside, &link);

        if result.is_ok() {
            assert!(scan_roots(&[root]).is_empty());
        }
    }

    #[test]
    fn entry_shape_remains_public_and_value_comparable() {
        let original = Entry {
            name: "Sample".to_owned(),
            path: "C:\\Programs\\Sample.exe".to_owned(),
        };
        let cloned = original.clone();
        assert_eq!(cloned, original);
        let _debug = format!("{cloned:?}");
    }
}
