use std::path::Path;
use windows::{Management::Deployment::PackageManager, core::HSTRING};

struct Executable<'a> {
    name: &'a str,
    publisher: &'a str,
    relative: &'a str,
}

fn package(path: &str) -> Option<Executable<'_>> {
    if !path
        .get(path.len().checked_sub(4)?..)?
        .eq_ignore_ascii_case(".exe")
    {
        return None;
    }
    let (drive, rest) = path.split_once(r":\")?;
    if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    let (folder, rest) = rest.split_once('\\')?;
    let (folder, rest) = if folder.eq_ignore_ascii_case("Program Files") {
        rest.split_once('\\')?
    } else {
        (folder, rest)
    };
    if !folder.eq_ignore_ascii_case("WindowsApps") {
        return None;
    }
    let (full, relative) = rest.split_once('\\')?;
    let mut fields = full.split('_');
    let (name, version, arch, _resource, publisher) = (
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
    );
    if fields.next().is_some()
        || name.is_empty()
        || arch.is_empty()
        || publisher.len() != 13
        || version.split('.').count() != 4
        || !version.split('.').all(|n| n.parse::<u16>().is_ok())
        || relative
            .split('\\')
            .any(|part| matches!(part, "" | ".." | ".") || part.contains([':', '/']))
    {
        return None;
    }
    Some(Executable {
        name,
        publisher,
        relative,
    })
}

pub fn same_executable(a: &str, b: &str) -> bool {
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    if !a.contains('_') || !b.contains('_') {
        return false;
    }
    let (Some(a), Some(b)) = (package(a), package(b)) else {
        return false;
    };
    a.name.eq_ignore_ascii_case(b.name)
        && a.publisher.eq_ignore_ascii_case(b.publisher)
        && a.relative.eq_ignore_ascii_case(b.relative)
}

fn application_id(xml: &str, relative: &str) -> Option<String> {
    let doc = resvg::usvg::roxmltree::Document::parse(xml).ok()?;
    let mut matches = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("Application")
                && n.parent().is_some_and(|p| p.has_tag_name("Applications"))
        })
        .filter(|n| {
            n.attribute("Executable")
                .is_some_and(|file| file.replace('/', "\\").eq_ignore_ascii_case(relative))
        })
        .filter_map(|n| n.attribute("Id"));
    let id = matches.next()?;
    (matches.next().is_none() && !id.is_empty()).then(|| id.to_owned())
}

pub struct Installed {
    pub file: String,
    pub entry: Option<String>,
}

// A pin can outlive the versioned installation directory. Use the current
// user's registered package and the exact executable within its manifest.
pub fn installed(path: &str) -> Option<Installed> {
    let exe = package(path)?;
    let family = format!("{}_{}", exe.name, exe.publisher);
    let manager = PackageManager::new().ok()?;
    let packages = manager
        .FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(&family))
        .ok()?;
    for p in packages {
        let Ok(root) = p.InstalledPath() else {
            continue;
        };
        let root = root.to_string();
        let file = Path::new(&root).join(exe.relative);
        if !file.is_file() {
            continue;
        }
        let entry = std::fs::read_to_string(Path::new(&root).join("AppxManifest.xml"))
            .ok()
            .and_then(|xml| application_id(&xml, exe.relative))
            .map(|id| format!(r"shell:AppsFolder\{family}!{id}"));
        return Some(Installed {
            file: file.to_string_lossy().into_owned(),
            entry,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_uses_the_matching_application_instead_of_a_helper() {
        let manifest = r#"<Package><Applications>
            <Application Id="Helper" Executable="app/helper.exe"/>
            <Application Id="Main" Executable="app/ChatGPT.exe"/>
        </Applications></Package>"#;
        assert_eq!(
            application_id(manifest, r"app\ChatGPT.exe").as_deref(),
            Some("Main")
        );
        assert_eq!(application_id(manifest, "ChatGPT.exe"), None);
        assert_eq!(
            application_id(
                &manifest.replace("helper.exe", "ChatGPT.exe"),
                r"app\ChatGPT.exe"
            ),
            None
        );
    }
}
