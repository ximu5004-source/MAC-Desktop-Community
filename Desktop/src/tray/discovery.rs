use std::{collections::HashSet, fmt, time::Duration};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{Com::*, Ole::*},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{Interface, Result, w},
};

// Explorer exposes a runtime ID for each button independently of its tooltip.
fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
    unsafe {
        let raw = element.GetRuntimeId().ok()?;
        if raw.is_null() {
            return None;
        }
        let id = (|| {
            if SafeArrayGetDim(raw) != 1 || SafeArrayGetElemsize(raw) != size_of::<i32>() as u32 {
                return None;
            }
            let first = SafeArrayGetLBound(raw, 1).ok()?;
            let last = SafeArrayGetUBound(raw, 1).ok()?;
            if !(0..64).contains(&last.checked_sub(first)?) {
                return None;
            }
            (first..=last)
                .map(|index| {
                    let mut value = 0i32;
                    SafeArrayGetElement(raw, &index, (&raw mut value).cast()).ok()?;
                    Some(value)
                })
                .collect()
        })();
        let _ = SafeArrayDestroy(raw);
        id
    }
}

pub(super) const UNNAMED: &str = "托盘图标";

pub(super) struct Button {
    pub name: String,
    pub title: String,
    pub element: IUIAutomationElement,
    pub runtime: Option<Vec<i32>>,
    pub hidden: bool,
}

#[derive(Default)]
pub(super) struct Scan {
    pub buttons: Vec<Button>,
    pub main_ready: bool,
    pub hidden_ready: bool,
    pub stats: Stats,
}

/// Counts only. Never export tooltip text, runtime IDs or application paths.
#[derive(Clone, Copy, Default)]
pub(super) struct Stats {
    pub main_root: usize,
    pub main_bridge: usize,
    pub overflow_root: usize,
    pub overflow_bridge: usize,
    pub bridge_added: usize,
    pub site_added: usize,
    pub duplicates: usize,
    pub uia_errors: usize,
    pub overflow_hosts: usize,
    pub overflow_expected: usize,
    pub chevron: bool,
    pub retries: usize,
}

impl fmt::Display for Stats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "main_root={} main_bridge={} overflow_root={} overflow_bridge={} bridge_added={} site_added={} duplicates={} uia_errors={} overflow_hosts={} overflow_expected={} chevron={} retries={}",
            self.main_root,
            self.main_bridge,
            self.overflow_root,
            self.overflow_bridge,
            self.bridge_added,
            self.site_added,
            self.duplicates,
            self.uia_errors,
            self.overflow_hosts,
            self.overflow_expected,
            self.chevron,
            self.retries
        )
    }
}

fn is_chevron(id: &str, label: &str) -> bool {
    // OverflowButton also names the overflow for running taskbar windows.
    // Only the dedicated notification chevron has an unambiguous ID.
    id == "NotificationChevron"
        || (matches!(id, "SystemTrayIcon" | "OverflowButton")
            && matches!(
                label
                    .trim()
                    .trim_end_matches(['。', '.'])
                    .to_lowercase()
                    .as_str(),
                "显示隐藏的图标"
                    | "显示隐藏图标"
                    | "顯示隱藏的圖示"
                    | "顯示隱藏圖示"
                    | "show hidden icons"
                    | "notification chevron"
                    | "隠れているインジケーターを表示します"
                    | "ausgeblendete symbole einblenden"
                    | "afficher les icônes cachées"
                    | "mostrar iconos ocultos"
                    | "mostra icone nascoste"
            ))
}

fn pid(hwnd: HWND) -> u32 {
    let mut value = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut value));
    }
    value
}

struct Reader {
    api: IUIAutomation,
    filter: IUIAutomationCondition,
    cache: Option<IUIAutomationCacheRequest>,
}

#[derive(Default)]
struct Area {
    buttons: Vec<Button>,
    chevron: Option<IUIAutomationElement>,
    errors: usize,
    expected: usize,
}

// Insert newly discovered items before their next common neighbour. Equal
// labels do not identify a button: multiple instances often share one tooltip.
fn merge_view<T>(rows: &mut Vec<T>, view: Vec<T>, same: impl Fn(&T, &T) -> bool) -> usize {
    let mut pending = Vec::new();
    let before = rows.len();
    for button in view {
        if let Some(anchor) = rows.iter().position(|row| same(row, &button)) {
            if !pending.is_empty() {
                rows.splice(anchor..anchor, pending.drain(..));
            }
        } else {
            pending.push(button);
        }
    }
    rows.extend(pending);
    rows.len() - before
}

fn overflow_ready(main_ready: bool, count: usize, errors: usize, stats: &Stats) -> bool {
    errors == 0
        && count >= stats.overflow_expected
        && (count != 0 || (main_ready && !stats.chevron))
}

impl Reader {
    fn new() -> Result<Self> {
        unsafe {
            let api: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let filter = api.CreateTrueCondition()?;
            // Read the raw XAML tree in one call per view. Keep the live
            // elements for Invoke and ShowContextMenu on the caller's thread.
            let cache = api
                .CreateCacheRequest()
                .and_then(|cache| {
                    cache.SetTreeFilter(&api.RawViewCondition()?)?;
                    for property in [
                        UIA_AutomationIdPropertyId,
                        UIA_ClassNamePropertyId,
                        UIA_NamePropertyId,
                        UIA_SizeOfSetPropertyId,
                        UIA_PositionInSetPropertyId,
                    ] {
                        cache.AddProperty(property)?;
                    }
                    Ok(cache)
                })
                .ok();
            Ok(Self { api, filter, cache })
        }
    }

    fn collect(&self, host: HWND, hidden: bool) -> Result<Area> {
        let mut area = Area::default();
        unsafe {
            let root = self.api.ElementFromHandle(host)?;
            let group = match self.cache.as_ref().and_then(|cache| {
                root.FindAllBuildCache(TreeScope_Descendants, &self.filter, cache)
                    .ok()
            }) {
                Some(group) => group,
                None => root.FindAll(TreeScope_Descendants, &self.filter)?,
            };
            for i in 0..group.Length()? {
                let Ok(element) = group.GetElement(i) else {
                    area.errors += 1;
                    continue;
                };
                let Ok(mut id) = element
                    .CachedAutomationId()
                    .or_else(|_| element.CurrentAutomationId())
                else {
                    area.errors += 1;
                    continue;
                };
                // SystemTray.NormalButton also covers system controls. Never
                // turn an unidentified one into an app icon.
                if id.is_empty()
                    && element
                        .CachedClassName()
                        .or_else(|_| element.CurrentClassName())
                        .is_ok_and(|v| v == "SystemTray.NormalButton")
                {
                    id = element.CurrentAutomationId().unwrap_or_default();
                    if id.is_empty() {
                        area.errors += 1;
                    }
                }
                let label = || {
                    element
                        .CachedName()
                        .or_else(|_| element.CurrentName())
                        .unwrap_or_default()
                        .to_string()
                };
                if id != "NotifyItemIcon" {
                    if !hidden
                        && (id == "SystemTrayIcon"
                            || id == "NotificationChevron"
                            || id == "OverflowButton")
                        && is_chevron(&id.to_string(), &label())
                    {
                        area.chevron = Some(element);
                    }
                    continue;
                }
                if hidden
                    && let Ok(item) = element.cast::<IUIAutomationElement4>()
                    && let (Ok(pos), Ok(total)) =
                        (item.CachedPositionInSet(), item.CachedSizeOfSet())
                    && (1..=total).contains(&pos)
                {
                    // Some providers report the full flyout size before all
                    // item peers are available. Zero means no metadata.
                    area.expected = area.expected.max(total as usize);
                }
                let title = label();
                let mut name = title
                    .lines()
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or_default()
                    .to_owned();
                if name.is_empty() {
                    name = element
                        .CurrentHelpText()
                        .unwrap_or_default()
                        .to_string()
                        .trim()
                        .to_owned();
                }
                let runtime = runtime_id(&element);
                if name.is_empty() {
                    name = UNNAMED.into();
                }
                area.buttons.push(Button {
                    name,
                    title,
                    element,
                    runtime,
                    hidden,
                });
            }
        }
        Ok(area)
    }

    fn view(&self, host: HWND, hidden: bool) -> Area {
        self.collect(host, hidden).unwrap_or_else(|_| Area {
            errors: 1,
            ..Area::default()
        })
    }

    fn merge(&self, area: &mut Area, other: Area, stats: &mut Stats) -> usize {
        area.chevron = area.chevron.take().or(other.chevron);
        area.errors += other.errors;
        area.expected = area.expected.max(other.expected);
        let count = other.buttons.len();
        let added = merge_view(&mut area.buttons, other.buttons, |a, b| {
            match (&a.runtime, &b.runtime) {
                (Some(left), Some(right)) => left == right,
                _ => unsafe { self.api.CompareElements(&a.element, &b.element) }
                    .is_ok_and(|same| same.as_bool()),
            }
        });
        stats.duplicates += count - added;
        added
    }

    fn area(&self, host: HWND, hidden: bool, stats: &mut Stats) -> Area {
        let mut area = self.view(host, hidden);
        if hidden {
            stats.overflow_root += area.buttons.len();
        } else {
            stats.main_root += area.buttons.len();
        }
        // A non-empty shell tree can still omit part of the XAML controls.
        let mut after = None;
        while let Ok(bridge) = unsafe {
            FindWindowExW(
                Some(host),
                after,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                None,
            )
        } {
            after = Some(bridge);
            let inner = self.view(bridge, hidden);
            if hidden {
                stats.overflow_bridge += inner.buttons.len();
            } else {
                stats.main_bridge += inner.buttons.len();
            }
            let added = self.merge(&mut area, inner, stats);
            stats.bridge_added += added;
            let mut site = None;
            while let Ok(input) = unsafe {
                FindWindowExW(
                    Some(bridge),
                    site,
                    w!("Windows.UI.Input.InputSite.WindowClass"),
                    None,
                )
            } {
                site = Some(input);
                let added = self.merge(&mut area, self.view(input, hidden), stats);
                stats.site_added += added;
            }
        }
        stats.uia_errors += area.errors;
        area
    }

    fn read(&self, taskbar: HWND) -> Scan {
        let explorer = pid(taskbar);
        let mut stats = Stats::default();
        let main = self.area(taskbar, false, &mut stats);
        stats.chevron = main.chevron.is_some();
        let main_ready = main.errors == 0 && (!main.buttons.is_empty() || stats.chevron);
        let mut buttons = main.buttons;
        for class in [
            w!("TopLevelWindowForOverflowXamlIsland"),
            w!("NotifyIconOverflowWindow"),
        ] {
            let mut after = None;
            while let Ok(host) = unsafe { FindWindowExW(None, after, class, None) } {
                after = Some(host);
                if explorer == 0 || pid(host) != explorer {
                    continue;
                }
                stats.overflow_hosts += 1;
                let hidden = self.area(host, true, &mut stats);
                stats.overflow_expected = stats.overflow_expected.max(hidden.expected);
                buttons.extend(hidden.buttons);
            }
        }
        let mut seen = HashSet::new();
        let total = buttons.len();
        buttons.retain(|item| {
            item.runtime
                .as_ref()
                .is_none_or(|id| seen.insert(id.clone()))
        });
        stats.duplicates += total - buttons.len();
        // A second copy of a main-row button does not prove that Explorer
        // has published the collapsed area yet.
        let count = buttons.iter().filter(|item| item.hidden).count();
        let hidden_ready =
            overflow_ready(main_ready, count, stats.uia_errors - main.errors, &stats);
        Scan {
            buttons,
            main_ready,
            hidden_ready,
            stats,
        }
    }
}

pub(super) fn chevron() -> Option<IUIAutomationElement> {
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
    let explorer = pid(taskbar);
    let button = Reader::new()
        .ok()?
        .area(taskbar, false, &mut Stats::default())
        .chevron?;
    // Revalidate the current target before the user-requested action. The
    // shell can rebuild the XAML tree between collection and activation.
    unsafe {
        if explorer == 0
            || button.CurrentProcessId().ok()? as u32 != explorer
            || !button.CurrentIsEnabled().ok()?.as_bool()
        {
            return None;
        }
        let id = button.CurrentAutomationId().ok()?.to_string();
        let name = button.CurrentName().unwrap_or_default().to_string();
        is_chevron(&id, &name).then_some(button)
    }
}

fn read_once() -> Result<Scan> {
    // FindWindow does not set the last error when Explorer is restarting.
    // An absent host is an incomplete scan, never proof of an empty tray.
    let Ok(taskbar) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }) else {
        return Ok(Scan::default());
    };
    Ok(Reader::new()?.read(taskbar))
}

// A retry during XAML reconstruction may temporarily lose a whole tree.
// Prefer a complete result, then the most populated single observation.
// Never combine live action handles from different points in time.
fn quality(main: bool, hidden: bool, count: usize) -> (bool, usize, bool) {
    (main && hidden, count, main || hidden)
}

pub(super) fn read() -> Result<Scan> {
    let mut result = read_once();
    for (i, wait) in [60, 140].into_iter().enumerate() {
        if result
            .as_ref()
            .is_ok_and(|scan| scan.main_ready && scan.hidden_ready)
        {
            break;
        }
        // A concurrent Explorer refresh can also interrupt UI Automation creation.
        std::thread::sleep(Duration::from_millis(wait));
        result = match (result, read_once()) {
            (Ok(before), Ok(after))
                if quality(before.main_ready, before.hidden_ready, before.buttons.len())
                    > quality(after.main_ready, after.hidden_ready, after.buttons.len()) =>
            {
                Ok(before)
            }
            (before, after) => after.or(before),
        };
        if let Ok(scan) = &mut result {
            scan.stats.retries = i + 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Stats, is_chevron, merge_view, overflow_ready, quality};

    #[test]
    fn retries_preserve_a_partial_view_until_a_complete_read() {
        assert!(quality(true, false, 10) > quality(true, false, 6));
        assert!(quality(true, false, 6) > quality(false, false, 0));
        assert!(quality(true, true, 6) > quality(true, false, 10));
    }

    #[test]
    fn partial_main_and_bridge_preserve_each_others_buttons_and_order() {
        let mut rows = vec![(1, "Chat"), (3, "Mail"), (5, "Chat")];
        let bridge = vec![(2, "Chat"), (3, "Mail (2)"), (4, "Audio"), (5, "Chat")];
        let same = |a: &(i32, &str), b: &(i32, &str)| a.0 == b.0;
        assert_eq!(merge_view(&mut rows, bridge, same), 2);
        assert_eq!(
            rows,
            [
                (1, "Chat"),
                (2, "Chat"),
                (3, "Mail"),
                (4, "Audio"),
                (5, "Chat")
            ]
        );
        let site = rows.clone();
        assert_eq!(merge_view(&mut rows, site, same), 0);
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn empty_parent_and_multiple_partial_bridges_form_one_list() {
        let mut rows = Vec::new();
        assert_eq!(merge_view(&mut rows, vec![2, 4, 6], i32::eq), 3);
        assert_eq!(merge_view(&mut rows, vec![1, 2, 3, 4, 5, 6], i32::eq), 3);
        assert_eq!(merge_view(&mut rows, vec![1, 2, 3, 4], i32::eq), 0);
        assert_eq!(rows, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn collapsed_duplicates_read_failures_and_partial_sets_are_not_removals() {
        let mut stats = Stats::default();
        assert!(overflow_ready(true, 0, 0, &stats));
        assert!(!overflow_ready(false, 0, 0, &stats));
        stats.chevron = true;
        assert!(!overflow_ready(true, 0, 0, &stats));
        assert!(!overflow_ready(true, 4, 1, &stats));
        assert!(overflow_ready(true, 4, 0, &stats));
        stats.overflow_expected = 10;
        assert!(!overflow_ready(true, 4, 0, &stats));
        assert!(overflow_ready(true, 10, 0, &stats));
    }
    #[test]
    fn shell_buttons_and_notification_tooltips_are_distinct() {
        assert!(is_chevron("SystemTrayIcon", "显示隐藏的图标"));
        assert!(is_chevron("SystemTrayIcon", "Show hidden icons"));
        assert!(is_chevron("NotificationChevron", ""));
        assert!(is_chevron("OverflowButton", "显示隐藏的图标。"));
        assert!(!is_chevron("OverflowButton", ""));
        assert!(!is_chevron("OverflowButton", "任务栏溢出"));
        assert!(!is_chevron("OverflowButton", "More apps"));
        assert!(!is_chevron("NotifyItemIcon", "显示隐藏的图标"));
        assert!(!is_chevron("SystemTrayIcon", "输入指示"));
    }
}
