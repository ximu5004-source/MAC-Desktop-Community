#[derive(Default)]
pub struct BinState {
    full: bool,
    reading: bool,
    pending: bool,
}

impl BinState {
    pub fn start(&mut self) -> bool {
        if self.reading {
            self.pending = true;
            return false;
        }
        self.reading = true;
        true
    }

    pub fn finish(&mut self, value: Option<bool>) -> (bool, bool) {
        self.reading = false;
        let repeat = std::mem::take(&mut self.pending);
        let old = self.full;
        self.full = value.unwrap_or(old);
        (old != self.full, repeat)
    }

    pub fn icon(&self) -> usize {
        usize::from(self.full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emptying_during_refresh_rechecks_the_shell_and_keeps_last_valid_status() {
        let mut bin = BinState::default();
        assert_eq!(bin.icon(), 0);
        assert!(bin.start());
        assert!(!bin.start());
        assert!(!bin.start());
        assert_eq!(bin.finish(Some(true)), (true, true));
        assert_eq!(bin.icon(), 1);
        assert!(bin.start());
        assert_eq!(bin.finish(None), (false, false));
        assert_eq!(bin.icon(), 1);
        assert!(bin.start());
        assert_eq!(bin.finish(Some(false)), (true, false));
        assert_eq!(bin.icon(), 0);
    }
}
