use super::{Mask, Wake, Watch};
use crate::native::stress;
use std::time::Instant;
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::Gdi::{CreateRectRgn, GetWindowRgnBox, NULLREGION, SetWindowRgn},
        System::Threading::{CreateEventW, SetEvent},
        UI::{Accessibility::NotifyWinEvent, WindowsAndMessaging::*},
    },
    core::{Owned, w},
};

#[test]
#[ignore = "exercises taskbar region changes on a private Win32 desktop"]
fn isolated_taskbar_watch_repairs_both_regions_and_restores_originals() {
    stress::isolated(|| unsafe {
        stress::assert_worker_desktop();
        let stop = Owned::new(CreateEventW(None, true, false, None).unwrap());
        let bars = [0, -320].map(|x| {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Taskbar fixture"),
                WS_POPUP,
                x,
                0,
                320,
                48,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        });
        // One original region is unset and the other must be restored exactly.
        let custom = CreateRectRgn(1, 2, 318, 47);
        assert!(!custom.is_invalid());
        assert_ne!(SetWindowRgn(bars[1], Some(custom), false), 0);
        let region = |h| {
            let mut rect = RECT::default();
            (GetWindowRgnBox(h, &mut rect), rect)
        };
        let originals = bars.map(region);
        let mut masks = bars.map(|h| Mask::hide(h, true).unwrap());
        let mut watch = Watch::default();
        watch.sync(&bars[..1]);
        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, bars[1], 0, 0);
        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, bars[0], OBJID_CARET.0, 0);
        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, bars[0], 0, 1);
        assert_eq!(watch.wait(*stop, 20), Wake::Timer);

        // The PID stays the same when a second monitor joins.
        watch.sync(&bars);
        let mut timings = Vec::new();
        for cycle in 0..128 {
            let i = cycle % bars.len();
            let h = bars[i];
            assert_eq!(region(h).0, NULLREGION);
            assert_ne!(SetWindowRgn(h, None, false), 0);
            assert_ne!(region(h).0, NULLREGION);
            let start = Instant::now();
            NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, h, 0, 0);
            let wake = watch.wait(*stop, 500);
            assert_eq!(wake, Wake::Changed, "missed reset {cycle}");
            for mask in &mut masks {
                assert!(mask.sync_taskbar(wake));
            }
            timings.push(start.elapsed().as_micros());
            assert!(bars.iter().all(|&bar| region(bar).0 == NULLREGION));
        }
        stress::stats("taskbar_event_to_repair", timings);
        drop(masks);
        assert_eq!(bars.map(region), originals);

        // A removed bar forces rediscovery even in a burst of location events.
        NotifyWinEvent(EVENT_OBJECT_DESTROY, bars[1], 0, 0);
        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, bars[0], 0, 0);
        stress::pump();
        assert_eq!(watch.wait(*stop, 500), Wake::Discover);
        watch.sync(&[]);
        for h in bars {
            DestroyWindow(h).unwrap();
        }
        SetEvent(*stop).unwrap();
        assert_eq!(watch.wait(*stop, 500), Wake::Stop);
    });
}
