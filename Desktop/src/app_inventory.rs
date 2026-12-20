use windows::Management::Deployment::PackageManager;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
};

const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const FILE_EXTS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
const URL_ASSOCIATIONS_KEY: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Program {
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub location: String,
    pub uninstall: Option<String>,
    pub modify: Option<String>,
}

fn string_value(key: &RegKey, name: &str) -> Option<String> {
    key.get_value::<String, _>(name).ok()
}

fn string_value_or_empty(key: &RegKey, name: &str) -> String {
    string_value(key, name).unwrap_or_default()
}

fn dword_is_nonzero(key: &RegKey, name: &str) -> bool {
    matches!(key.get_value::<u32, _>(name), Ok(value) if value != 0)
}

fn read_uninstall_view(hive: RegKey, view: u32) -> Vec<Program> {
    let Ok(uninstall_key) = hive.open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | view) else {
        return Vec::new();
    };

    uninstall_key
        .enum_keys()
        .filter_map(Result::ok)
        .filter_map(|subkey_name| {
            let app_key = uninstall_key
                .open_subkey_with_flags(&subkey_name, KEY_READ | view)
                .ok()?;
            if dword_is_nonzero(&app_key, "SystemComponent")
                || dword_is_nonzero(&app_key, "NoDisplay")
            {
                return None;
            }

            let name = string_value(&app_key, "DisplayName")?;
            if name.trim().is_empty() {
                return None;
            }

            Some(Program {
                name,
                version: string_value_or_empty(&app_key, "DisplayVersion"),
                publisher: string_value_or_empty(&app_key, "Publisher"),
                location: string_value_or_empty(&app_key, "InstallLocation"),
                uninstall: string_value(&app_key, "UninstallString"),
                modify: string_value(&app_key, "ModifyPath"),
            })
        })
        .collect()
}

/// Reads visible uninstall entries from the current-user and machine registry views.
/// Uninstall and modify values are returned unchanged and are never executed.
pub fn programs() -> Vec<Program> {
    let mut entries = Vec::new();
    for (hive, view) in [
        (HKEY_CURRENT_USER, KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
    ] {
        entries.extend(read_uninstall_view(RegKey::predef(hive), view));
    }

    entries.sort_by(|left, right| {
        (
            &left.name,
            &left.version,
            &left.publisher,
            &left.location,
            &left.uninstall,
            &left.modify,
        )
            .cmp(&(
                &right.name,
                &right.version,
                &right.publisher,
                &right.location,
                &right.uninstall,
                &right.modify,
            ))
    });
    entries.dedup();
    entries
}

fn collect_user_choices(root: &RegKey, prefix: &str) -> Vec<(String, String)> {
    root.enum_keys()
        .filter_map(Result::ok)
        .filter_map(|identifier| {
            let identifier_key = root.open_subkey_with_flags(&identifier, KEY_READ).ok()?;
            let user_choice = identifier_key
                .open_subkey_with_flags("UserChoice", KEY_READ)
                .ok()?;
            let prog_id = string_value(&user_choice, "ProgId")?;
            if prog_id.trim().is_empty() {
                return None;
            }
            Some((format!("{prefix}{identifier}"), prog_id))
        })
        .collect()
}

/// Returns configured UserChoice identifiers and their ProgId values from HKCU.
/// Identifiers are prefixed with `file:` for extensions and `protocol:` for URL schemes.
pub fn associations() -> Vec<(String, String)> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut result = Vec::new();

    if let Ok(file_exts) = hkcu.open_subkey_with_flags(FILE_EXTS_KEY, KEY_READ) {
        result.extend(collect_user_choices(&file_exts, "file:"));
    }
    if let Ok(url_associations) = hkcu.open_subkey_with_flags(URL_ASSOCIATIONS_KEY, KEY_READ) {
        result.extend(collect_user_choices(&url_associations, "protocol:"));
    }

    result.sort();
    result.dedup();
    result
}

/// Returns installed non-framework packaged apps as display-name/package-family pairs.
pub fn packages() -> Vec<(String, String)> {
    let Ok(manager) = PackageManager::new() else {
        return Vec::new();
    };
    let Ok(installed) = manager.FindPackagesByUserSecurityId(&windows::core::HSTRING::new()) else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for package in installed {
        let Ok(is_framework) = package.IsFramework() else {
            continue;
        };
        let Ok(is_resource_package) = package.IsResourcePackage() else {
            continue;
        };
        if is_framework || is_resource_package {
            continue;
        }

        let Ok(display_name) = package.DisplayName() else {
            continue;
        };
        let Ok(package_id) = package.Id() else {
            continue;
        };
        let Ok(family_name) = package_id.FamilyName() else {
            continue;
        };

        let display_name = display_name.to_string();
        let family_name = family_name.to_string();
        if !display_name.trim().is_empty() && !family_name.trim().is_empty() {
            result.push((display_name, family_name));
        }
    }

    result.sort();
    result.dedup();
    result
}
