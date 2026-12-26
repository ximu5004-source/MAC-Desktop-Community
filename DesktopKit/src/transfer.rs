//! Small, non-owning window property. No file paths, pointers or progress
//! messages are sent to a foreign message loop.
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW},
    },
    core::w,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TransferState {
    /// Thousandths. None while enumerating the source.
    pub fraction: Option<u16>,
    pub paused: bool,
}
impl TransferState {
    pub fn from_totals(done: u64, total: u64, paused: bool) -> Self {
        Self {
            fraction: (total > 0)
                .then(|| ((done.min(total) as u128 * 1000) / total as u128) as u16),
            paused,
        }
    }
    fn encode(self) -> usize {
        0x4000
            | if self.paused { 0x0800 } else { 0 }
            | self.fraction.map_or(0, |v| v.min(1000) as usize + 1)
    }
    fn decode(v: usize) -> Option<Self> {
        if v & !0x0fff != 0x4000 || v & 0x07ff > 1001 {
            return None;
        }
        Some(Self {
            paused: v & 0x800 != 0,
            fraction: ((v & 0x7ff) as u16).checked_sub(1),
        })
    }
    pub fn read(window: HWND) -> Option<Self> {
        if window.0.is_null() {
            return None;
        }
        let value = unsafe { GetPropW(window, w!("MACDesktop.Files.Transfer.1")) };
        Self::decode(value.0 as usize)
    }
    pub fn set(window: HWND, state: Option<Self>) -> windows::core::Result<()> {
        if let Some(value) = state {
            unsafe {
                SetPropW(
                    window,
                    w!("MACDesktop.Files.Transfer.1"),
                    Some(HANDLE(value.encode() as *mut _)),
                )
            }
        } else {
            unsafe {
                let _ = RemovePropW(window, w!("MACDesktop.Files.Transfer.1"));
            }
            Ok(())
        }
    }
    pub fn combined(states: impl Iterator<Item = Self>) -> Option<Self> {
        let mut n = 0u64;
        let mut sum = Some(0u64);
        let mut paused = true;
        for value in states {
            n += 1;
            paused &= value.paused;
            sum = sum.zip(value.fraction).map(|(a, b)| a + b as u64);
        }
        (n != 0).then(|| Self {
            fraction: sum.map(|x| (x / n) as u16),
            paused,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn property_round_trip_and_pause() {
        for paused in [false, true] {
            for fraction in (0..=1000).map(Some).chain([None]) {
                let v = TransferState { paused, fraction };
                assert_eq!(TransferState::decode(v.encode()), Some(v));
            }
        }
        for invalid in [0, 1, 0xffff_4801, usize::MAX, 0x43ea] {
            assert_eq!(TransferState::decode(invalid), None)
        }
        let a = TransferState::from_totals(30, 100, true);
        let b = TransferState::from_totals(u64::MAX, u64::MAX, false);
        assert_eq!(
            TransferState::combined([a, b].into_iter()),
            Some(TransferState {
                fraction: Some(650),
                paused: false
            })
        );
        assert_eq!(TransferState::combined([].into_iter()), None);
    }
}
