//! NotifyIconSettings includes previous versions and copies of an app. A
//! tooltip is not an identifier, especially for the collapsed overflow area.
use super::{Item, Messenger, discovery, owner};
use crate::{inventory, shell};
use std::{collections::HashSet, path::Path};

#[cfg(test)]
mod live;

#[derive(Default, Debug)]
pub(super) struct Identity {
    pub path: String,
    pub possible: Vec<String>,
}

fn unique(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(p.to_lowercase()))
        .collect()
}

fn registered(name: &str, registry: &[(String, String)]) -> Vec<String> {
    if name == discovery::UNNAMED {
        return vec![];
    }
    if let Some(client) = Messenger::from_label(name) {
        return unique(
            registry
                .iter()
                .filter(|(_, path)| Messenger::from_path(path) == Some(client))
                .map(|(_, path)| path.clone()),
        );
    }
    let label = name.to_lowercase();
    // Keep every equally specific tooltip. A tie can only be broken by
    // stronger evidence, never by the order of the registry subkeys.
    let mut best = 0;
    let mut paths = vec![];
    for (key, path) in registry {
        let len = key.chars().count();
        if len < best || (len < 3 && *key != label) || !label.contains(key) {
            continue;
        }
        if len > best {
            paths.clear();
            best = len;
        }
        paths.push(path.clone());
    }
    unique(paths)
}

fn choices(name: &str, registered: Vec<String>, live: &[String]) -> Vec<String> {
    let client = Messenger::from_label(name);
    let running = unique(
        live.iter()
            .filter(|path| {
                client.is_some_and(|c| Messenger::from_path(path) == Some(c))
                    || registered
                        .iter()
                        .any(|p| shell::packaged::same_executable(p, path))
            })
            .cloned(),
    );
    if !running.is_empty() {
        return running;
    }
    // Process queries can be denied. Keep identifiable protected services.
    // Do not guess an owner from a display label when several copies remain.
    if registered.len() <= 1 && client.is_none() {
        return registered;
    }
    registered
        .into_iter()
        .filter(|p| Path::new(p).is_file())
        .collect()
}

// Several releases of the same packaged application can coexist. An exact
// path always wins; a family match is usable only for a single candidate.
fn matching_path<'a>(paths: &'a [String], target: &str) -> Option<&'a String> {
    if let Some(path) = paths.iter().find(|p| p.eq_ignore_ascii_case(target)) {
        return Some(path);
    }
    let mut matches = paths
        .iter()
        .filter(|p| shell::packaged::same_executable(p, target));
    let path = matches.next()?;
    matches.next().is_none().then_some(path)
}

fn prior<'a>(runtime: Option<&[i32]>, previous: &'a [Item]) -> Option<&'a Item> {
    let runtime = runtime?;
    let mut entries = previous
        .iter()
        .filter(|i| i.runtime.as_deref() == Some(runtime));
    let item = entries.next()?;
    (!item.path.is_empty() && entries.next().is_none()).then_some(item)
}

// One WindowsApps record may still name the previous installed version.
// Include that executable and known buttons with changed tooltips in the
// same process snapshot used for ambiguous labels.
fn process_paths<'a>(paths: &'a [String], prior: Option<&'a Item>) -> &'a [String] {
    match paths {
        [] => prior.map_or(&[], |item| std::slice::from_ref(&item.path)),
        [only]
            if !only
                .split(['\\', '/'])
                .any(|part| part.eq_ignore_ascii_case("WindowsApps")) =>
        {
            &[]
        }
        _ => paths,
    }
}

fn identify(
    mut possible: Vec<String>,
    old: Option<&Item>,
    live: &[String],
    owner: impl FnOnce() -> Option<String>,
) -> Identity {
    let resolved = |path| Identity {
        path,
        possible: vec![],
    };
    if possible.len() == 1 {
        return resolved(possible.pop().unwrap());
    }
    // Even a named icon can have no matching registry tooltip. The shell
    // can still identify a live owner by the button's bounds.
    if let Some(path) = owner() {
        if possible.is_empty() {
            return resolved(path);
        }
        if let Some(candidate) = matching_path(&possible, &path) {
            return resolved(candidate.clone());
        }
    }
    // Some apps replace the entire tooltip with a notification or progress.
    // Keep the pin only with a matching runtime ID and a still-running path.
    let candidates = if possible.is_empty() { live } else { &possible };
    if let Some(item) = old
        && let Some(path) = matching_path(candidates, &item.path)
    {
        return resolved(path.clone());
    }
    Identity {
        path: String::new(),
        possible,
    }
}

// When a second instance appears, Explorer usually supplies no bounds until
// the flyout opens. Only use elimination for a single unassigned live path
// and a single new button, with a distinct known owner for every other peer.
fn complete(names: &[&str], ids: &mut [Identity]) {
    for i in 0..ids.len() {
        let possible = &ids[i].possible;
        if possible.len() < 2 {
            continue;
        }
        let others: Vec<_> = ids
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i && names[*j] == names[i])
            .map(|(_, id)| &id.path)
            .collect();
        if others.len() + 1 != possible.len() || others.iter().any(|p| p.is_empty()) {
            continue;
        }
        let missing: Vec<_> = possible
            .iter()
            .filter(|p| {
                !others
                    .iter()
                    .any(|old| shell::packaged::same_executable(old, p))
            })
            .collect();
        if let [path] = missing.as_slice() {
            ids[i] = Identity {
                path: (*path).clone(),
                possible: vec![],
            };
        }
    }
}

pub(super) fn resolve(
    buttons: &[discovery::Button],
    registry: &[(String, String)],
    owners: &owner::Owners,
    previous: &[Item],
) -> Vec<Identity> {
    let names: Vec<_> = buttons.iter().map(|b| b.name.as_str()).collect();
    let matches: Vec<_> = names.iter().map(|n| registered(n, registry)).collect();
    let prior_items: Vec<_> = buttons
        .iter()
        .map(|b| prior(b.runtime.as_deref(), previous))
        .collect();
    let files: HashSet<_> = matches
        .iter()
        .zip(&prior_items)
        .flat_map(|(paths, old)| process_paths(paths, *old))
        .filter_map(|p| Path::new(p).file_name())
        .map(|name| name.to_string_lossy().to_lowercase())
        .collect();
    let clients: Vec<_> = names
        .iter()
        .filter_map(|name| Messenger::from_label(name))
        .collect();
    let mut live = vec![];
    if !files.is_empty() || !clients.is_empty() {
        // Share one process snapshot across messengers and all ambiguous names.
        inventory::process_match(
            |name| {
                files.contains(&name.to_lowercase())
                    || Messenger::from_path(name).is_some_and(|c| clients.contains(&c))
            },
            |path, _| {
                live.push(path.to_owned());
                false
            },
        );
    }
    let live = unique(live);
    let mut ids: Vec<_> = buttons
        .iter()
        .zip(matches)
        .zip(prior_items)
        .map(|((b, paths), old)| {
            let possible = choices(&b.name, paths, &live);
            identify(possible, old, &live, || {
                unsafe { b.element.CurrentBoundingRectangle() }
                    .ok()
                    .and_then(|bounds| owners.at(bounds))
            })
        })
        .collect();
    complete(&names, &mut ids);
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = r"C:\Apps\Client.exe";
    const B: &str = r"D:\Apps\Client.exe";
    fn paths() -> Vec<String> {
        vec![A.into(), B.into()]
    }
    fn previous() -> Item {
        Item {
            name: "Client".into(),
            path: A.into(),
            id: A.to_lowercase(),
            ordinal: 0,
            runtime: Some(vec![42, 123]),
            hidden: true,
            unread: Default::default(),
            possible: vec![],
        }
    }
    #[test]
    fn full_label_and_longest_substring_win_without_depending_on_registry_order() {
        let registry = vec![("alpha".into(), A.into()), ("alpha beta".into(), B.into())];
        assert_eq!(registered("Alpha Beta", &registry), [B]);
        assert_eq!(registered("New: Alpha Beta (online)", &registry), [B]);
        assert!(registered("Other", &registry).is_empty());
        assert!(registered(discovery::UNNAMED, &registry).is_empty());
    }
    #[test]
    fn equally_specific_matches_need_a_real_owner_in_either_registry_order() {
        let mut registry = vec![("alpha".into(), A.into()), ("bravo".into(), B.into())];
        for _ in 0..2 {
            let possible = registered("Alpha Bravo", &registry);
            assert_eq!(possible.len(), 2);
            assert!(
                identify(possible.clone(), None, &[], || None)
                    .path
                    .is_empty()
            );
            assert_eq!(identify(possible, None, &[], || Some(A.into())).path, A);
            registry.reverse();
        }
    }
    #[test]
    fn a_dynamic_tooltip_keeps_the_live_owner_but_never_guesses_by_position() {
        let old = [previous()];
        let known = prior(Some(&[42, 123]), &old);
        let new = prior(Some(&[42, 124]), &old);
        let live = paths();
        assert_eq!(process_paths(&[], known), [A]);
        assert!(process_paths(&[], new).is_empty());
        assert_eq!(identify(vec![], known, &live, || None).path, A);
        assert_eq!(identify(vec![], None, &[], || Some(B.into())).path, B);
        assert_eq!(identify(vec![], known, &live, || Some(B.into())).path, B);
        assert!(identify(vec![], new, &live, || None).path.is_empty());
        assert!(
            identify(vec![], known, &[B.into()], || None)
                .path
                .is_empty()
        );
        assert!(prior(None, &old).is_none());
        assert!(prior(Some(&[42, 123]), &[previous(), previous()]).is_none());
    }
    #[test]
    fn package_update_uses_live_path_but_does_not_guess_between_active_versions() {
        let older =
            r"C:\Program Files\WindowsApps\Editor_1.0.0.0_x64__abcdefghijklm\bin\client.exe";
        let current = older.replace("_1.", "_2.");
        let preview = older.replace("_1.", "_3.");
        let helper = current.replace("client.exe", "helper.exe");
        let registry = vec![older.to_owned()];
        assert_eq!(process_paths(&registry, None), [older]);
        assert_eq!(
            choices("Client", registry, &[helper, current.clone()]),
            std::slice::from_ref(&current)
        );
        let both = vec![preview, current.clone()];
        assert!(matching_path(&both, older).is_none());
        assert_eq!(matching_path(&both, &current), Some(&current));
    }
    #[test]
    fn old_installations_and_repeated_registry_entries_do_not_win_over_the_live_path() {
        let registry = vec![
            ("client".into(), A.into()),
            ("client".into(), A.to_lowercase()),
            ("client".into(), B.into()),
        ];
        assert_eq!(registered("Client", &registry), paths());
        assert_eq!(
            choices("Client", paths(), &[B.into(), B.to_uppercase()]),
            [B]
        );
        assert_eq!(
            choices(
                "企业微信",
                vec![],
                &[r"C:\Weixin.exe".into(), r"D:\WXWork.exe".into()]
            ),
            [r"D:\WXWork.exe"]
        );
    }
    #[test]
    fn same_name_buttons_survive_reordering_but_cold_ambiguity_is_not_actionable() {
        let old = [previous()];
        let one = identify(paths(), prior(Some(&[42, 123]), &old), &[], || None);
        let two = identify(paths(), prior(Some(&[42, 125]), &old), &[], || None);
        assert_eq!(one.path, A);
        assert!(two.path.is_empty());
        let mut ids = [two, one];
        complete(&["Client", "Client"], &mut ids);
        assert_eq!(ids[0].path, B);
        assert!(ids[0].possible.is_empty());
        assert_eq!(ids[1].path, A);
        let mut cold = [
            identify(paths(), None, &[], || None),
            identify(paths(), None, &[], || None),
        ];
        complete(&["Client", "Client"], &mut cold);
        assert!(
            cold.iter()
                .all(|id| id.path.is_empty() && id.possible == paths())
        );
        assert_eq!(
            identify(paths(), prior(Some(&[42, 123]), &old), &[], || Some(
                B.into()
            ))
            .path,
            B
        );
    }
    #[test]
    fn ambiguous_scans_do_not_reassign_an_old_menu_by_ordinal() {
        let mut item = previous();
        item.runtime = Some(vec![42, 222]);
        item.path.clear();
        item.possible = paths();
        let scan = super::super::Snapshot {
            items: vec![item],
            main_ready: true,
            hidden_ready: true,
        };
        let updated = super::super::stable_icons(&[previous()], scan, &mut vec![]);
        assert!(updated[0].ambiguous_for(B));
        assert!(updated[0].path.is_empty());
    }
}
