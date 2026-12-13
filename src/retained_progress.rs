//! Fixed-size diagnostic evidence. Counters locate progress; they do not prove
//! elapsed time, global snapshot coherence, or the health of other tasks.

pub const COMMIT: u32 = 0x4148_5052;
pub const VERSION: u32 = 1;
pub const WORDS: usize = 17;
pub const SLOT_START: usize = 10;
pub const SLOT_COUNT: usize = 5;
pub const SELFTEST: u32 = 0x5354_414c;
pub const FEED_MS: u64 = 1_000;
pub const TIMEOUT_MS: u64 = 10_000;

/// `configured` records that HAL enable and the first feed returned. Progress is
/// the existing wrapping feeder slot, not a timestamp or hardware expiry proof.
pub fn readiness_line(
    configured: bool,
    selftest: bool,
    progress: u32,
) -> Result<heapless::String<160>, core::fmt::Error> {
    use core::fmt::Write;
    // Fixed policy fields avoid promoted u64 formatting constants in internal
    // DRAM. A policy change must update the receipt rather than silently drift.
    const { assert!(FEED_MS == 1_000 && TIMEOUT_MS == 10_000) };
    let mut line = heapless::String::new();
    writeln!(line,
        "INFO - Watchdog diagnostic: configured={} selftest={} feed_progress={:08x} feed_ms=1000 timeout_ms=10000",
        configured, selftest, progress)?;
    Ok(line)
}

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Task {
    Feeder,
    Button,
    Display,
    Uart,
    Filter,
}

/// Low byte is phase (0 unvisited, 1 waiting, 2 entered, 3 completed).
/// The upper 24 bits wrap; zero is also a valid counter after wrapping.
pub const fn next(previous: u32, phase: u8) -> u32 {
    (previous.wrapping_add(0x100) & 0xffff_ff00) | phase as u32
}

pub fn valid(words: &[u32; WORDS]) -> bool {
    words[0] == COMMIT
        && words[1] == VERSION
        && words[2] == !VERSION
        && words[3] <= 1
        && words[9] <= 1
        && words[16] == header_checksum(words)
        && words[SLOT_START..SLOT_START + SLOT_COUNT]
            .iter()
            .all(|word| word & 0xff <= 3)
        && matches!(words[15], 0 | SELFTEST)
}

/// Accidental-corruption guard for immutable metadata, not authentication or a
/// checksum of the concurrently updated progress slots.
pub fn header_checksum(words: &[u32; WORDS]) -> u32 {
    words[1..10].iter().fold(0x811c_9dc5, |sum, word| {
        (sum ^ word).wrapping_mul(0x0100_0193)
    })
}

pub fn revision_words(revision: &str) -> Option<[u32; 5]> {
    let bytes = revision.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut words = [0u32; 5];
    for (i, byte) in bytes.iter().copied().enumerate() {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        words[i / 8] = (words[i / 8] << 4) | u32::from(digit);
    }
    Some(words)
}

/// False prevents watchdog acquisition/arming in the firmware main path.
/// Commit remains zero until the caller publishes the complete RTC payload.
pub fn initialize(words: &mut [u32; WORDS], revision: &str, dirty: &str, selftest: bool) -> bool {
    words.fill(0);
    let Some(revision) = revision_words(revision) else {
        return false;
    };
    let dirty = match dirty {
        "true" => 1,
        "false" => 0,
        _ => return false,
    };
    words[1] = VERSION;
    words[2] = !VERSION;
    words[3] = selftest as u32;
    words[4..9].copy_from_slice(&revision);
    words[9] = dirty;
    words[16] = header_checksum(words);
    true
}

/// Explicit physical selftest arming, unarmed on EVERY boot. Requires stable
/// release, then both buttons continuously held for 1s, then stable release.
/// Press skew is allowed; bounce restarts the affected qualification interval.
/// No retained state can trigger this gesture.
#[derive(Default)]
pub struct Gesture {
    state: u8,
    since: u64,
}

impl Gesture {
    pub fn update(&mut self, a: bool, b: bool, now: u64) -> bool {
        let elapsed = now.wrapping_sub(self.since);
        match self.state {
            0 if !a && !b => {
                self.state = 1;
                self.since = now;
            }
            1 if a || b => self.state = 0,
            1 if elapsed >= 100 => self.state = 2,
            2 if a && b => {
                self.state = 3;
                self.since = now;
            }
            3 if !a || !b => self.state = 2,
            3 if elapsed >= 1_000 => self.state = 4,
            4 if !a && !b => {
                self.state = 5;
                self.since = now;
            }
            5 if a || b => self.state = 4,
            5 if elapsed >= 100 => {
                self.state = 6;
                return true;
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_receipt_distinguishes_configuration_mode_and_progress() {
        let before = readiness_line(false, true, 0).unwrap();
        assert_eq!(before.as_str(),
            "INFO - Watchdog diagnostic: configured=false selftest=true feed_progress=00000000 feed_ms=1000 timeout_ms=10000\n");
        let first = next(0, 3);
        let later = next(next(first, 2), 3);
        assert_eq!(readiness_line(true, true, first).unwrap().as_str(),
            "INFO - Watchdog diagnostic: configured=true selftest=true feed_progress=00000103 feed_ms=1000 timeout_ms=10000\n");
        assert_eq!(readiness_line(true, false, later).unwrap().as_str(),
            "INFO - Watchdog diagnostic: configured=true selftest=false feed_progress=00000303 feed_ms=1000 timeout_ms=10000\n");
        assert_eq!(readiness_line(false, false, u32::MAX).unwrap().len(), 113);
        // Both booleans' longest spelling is false; u32 hex width is always 8.
        // Exhaust both booleans and the numeric endpoints to prove the bound.
        for configured in [false, true] {
            for selftest in [false, true] {
                for progress in [0, u32::MAX] {
                    let line = readiness_line(configured, selftest, progress).unwrap();
                    assert!(line.len() <= 113);
                }
            }
        }
    }

    fn record() -> [u32; WORDS] {
        let mut words = [0; WORDS];
        words[0] = COMMIT;
        words[1] = VERSION;
        words[2] = !VERSION;
        words[16] = header_checksum(&words);
        words
    }

    #[test]
    fn publication_cuts_corruption_and_consume_once() {
        let expected = record();
        let mut words = [0; WORDS];
        for index in 1..WORDS {
            words[index] = expected[index];
            assert!(!valid(&words));
        }
        words[0] = COMMIT;
        assert!(valid(&words));
        for index in 0..WORDS {
            let mut bad = words;
            bad[index] = u32::MAX;
            assert!(!valid(&bad));
        }
        words[0] = 0;
        assert!(!valid(&words));
    }

    #[test]
    fn phase_counter_wrap_is_valid() {
        assert_eq!(next(0xffff_ff03, 2), 2);
        assert_eq!(next(2, 1), 0x101);
    }

    #[test]
    fn checksum_valid_headers_still_require_supported_version_and_boolean_flags() {
        let base = record();
        for (index, invalid) in [(1, VERSION + 1), (2, VERSION), (3, 2), (9, 2)] {
            let mut words = base;
            words[index] = invalid;
            words[16] = header_checksum(&words);
            assert!(!valid(&words), "accepted invalid header word {index}");
        }
        // A newer internally consistent version must also be rejected.
        let mut words = base;
        words[1] = VERSION + 1;
        words[2] = !words[1];
        words[16] = header_checksum(&words);
        assert!(!valid(&words));
        // Known dirty=true is supported metadata, not malformed metadata.
        words = base;
        words[3] = 1;
        words[9] = 1;
        words[16] = header_checksum(&words);
        assert!(valid(&words));
    }

    #[test]
    fn identity_is_all_or_unknown() {
        assert_eq!(
            revision_words("0123456789abcdef0123456789abcdef01234567"),
            Some([0x01234567, 0x89abcdef, 0x01234567, 0x89abcdef, 0x01234567])
        );
        assert_eq!(
            revision_words("0123456789abcdef0123456789abcdef0123456g"),
            None
        );
        assert_eq!(revision_words("unknown"), None);
        assert_eq!(
            revision_words("é23456789abcdef0123456789abcdef012345678"),
            None
        );
    }

    #[test]
    fn unknown_build_metadata_disables_watchdog_readiness() {
        let mut words = [u32::MAX; WORDS];
        assert!(!initialize(&mut words, "unknown", "true", true));
        assert!(!valid(&words));
        assert!(!initialize(
            &mut words,
            "0123456789abcdef0123456789abcdef01234567",
            "unknown",
            true
        ));
        assert!(!valid(&words));
        assert!(initialize(
            &mut words,
            "0123456789abcdef0123456789abcdef01234567",
            "false",
            true
        ));
        assert!(!valid(&words));
        words[0] = COMMIT;
        assert!(valid(&words));
    }

    #[test]
    fn staggered_press_and_bounce_restart_qualification_without_discarding_gesture() {
        for swap_buttons in [false, true] {
            let mut g = Gesture::default();
            for (a, b, now) in [
                (false, false, 0),
                (false, false, 100),
                (true, false, 200), // ordinary human press skew
                (true, true, 260),
                (false, true, 280), // contact bounce restarts the entire hold
                (true, true, 300),
                (true, true, 1_299),
                (true, true, 1_300),  // qualified, but not yet released
                (false, true, 1_320), // sequential release is allowed
                (false, false, 1_360),
                (true, false, 1_380), // release bounce restarts all 100ms
                (false, false, 1_400),
                (false, false, 1_499),
            ] {
                let (a, b) = if swap_buttons { (b, a) } else { (a, b) };
                assert!(!g.update(a, b, now), "premature acceptance at {now}");
            }
            assert!(g.update(false, false, 1_500));
            assert!(!g.update(false, false, 1_600));
            assert!(!g.update(true, true, 1_700));
            assert!(!g.update(true, true, 2_700));
            assert!(!g.update(false, false, 2_800));
            assert!(!g.update(false, false, 2_900));
        }
    }

    #[test]
    fn initial_release_bounce_requires_a_fresh_continuous_release() {
        let mut g = Gesture::default();
        for (a, b, now) in [
            (true, true, 0),
            (false, false, 100),
            (true, false, 180),
            (false, false, 200),
            (false, false, 299),
            (true, true, 300),
            (true, true, 5_000),
            (false, false, 5_100),
            (false, false, 5_200),
            (true, true, 5_300),
            (true, true, 6_300),
            (false, false, 6_400),
            (false, false, 6_499),
        ] {
            assert!(!g.update(a, b, now));
        }
        assert!(g.update(false, false, 6_500));
    }

    #[test]
    fn fresh_gesture_required_even_after_reset_with_erased_evidence() {
        for _reset_or_invalid_record in 0..4 {
            let mut g = Gesture::default();
            for now in [0, 100, 1_000, 20_000] {
                assert!(!g.update(true, true, now));
            }
            assert!(!g.update(false, false, 20_100));
            assert!(!g.update(false, false, 20_200));
            assert!(!g.update(true, true, 20_300));
            assert!(!g.update(true, true, 21_300));
            assert!(!g.update(false, false, 21_400));
            assert!(g.update(false, false, 21_500));
            for now in [22_000, 23_000, 24_000] {
                assert!(!g.update(false, false, now));
                assert!(!g.update(true, true, now));
            }
        }
    }

    #[test]
    fn single_buttons_and_brief_chords_never_accumulate_hold_time() {
        for swap_buttons in [false, true] {
            let mut g = Gesture::default();
            for (a, b, now) in [
                (false, false, 0),
                (false, false, 100),
                (true, false, 200),
                (true, false, 20_000),
                (false, false, 20_100),
                (false, false, 20_200),
                (true, true, 20_300),
                (true, true, 21_299),
                (false, true, 21_300), // no positive both-held sample at 1s
                (true, true, 21_320),
                (true, true, 22_319),
                (false, false, 22_320),
                (false, false, 30_000),
            ] {
                let (a, b) = if swap_buttons { (b, a) } else { (a, b) };
                assert!(!g.update(a, b, now));
            }
        }
    }
}

/// Single-use display acknowledgment for the diagnostic gesture. No timeouts,
/// allocation, or extra task. Failed/unavailable display never permits a stall.
#[cfg(any(feature = "m5-retained-progress-selftest", test))]
pub struct RebootNotice(core::sync::atomic::AtomicU8);

#[cfg(any(feature = "m5-retained-progress-selftest", test))]
impl Default for RebootNotice {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(feature = "m5-retained-progress-selftest", test))]
impl RebootNotice {
    const IDLE: u8 = 0;
    const REQUESTED: u8 = 1;
    const DRAWING: u8 = 2;
    const RENDERED: u8 = 3;
    const FAILED: u8 = 4;

    pub const fn new() -> Self {
        Self(core::sync::atomic::AtomicU8::new(Self::IDLE))
    }
    pub fn request(&self) -> bool {
        self.transition(Self::IDLE, Self::REQUESTED)
    }
    pub fn take(&self) -> bool {
        self.transition(Self::REQUESTED, Self::DRAWING)
    }
    pub fn complete(&self, success: bool) {
        if success {
            // A spurious success without an owned draw cannot authorize stall.
            self.transition(Self::DRAWING, Self::RENDERED);
        } else {
            self.0
                .store(Self::FAILED, core::sync::atomic::Ordering::Release);
        }
    }
    pub fn rendered(&self) -> bool {
        self.0.load(core::sync::atomic::Ordering::Acquire) == Self::RENDERED
    }
    fn transition(&self, from: u8, to: u8) -> bool {
        self.0
            .compare_exchange(
                from,
                to,
                core::sync::atomic::Ordering::AcqRel,
                core::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    }
}

#[cfg(test)]
mod notice_tests {
    use super::RebootNotice;
    #[test]
    fn requires_owned_completed_draw_and_never_rearms() {
        let n = RebootNotice::new();
        n.complete(true);
        assert!(!n.rendered());
        assert!(!n.take());
        assert!(n.request());
        assert!(!n.request());
        assert!(!n.rendered());
        assert!(n.take());
        assert!(!n.take());
        assert!(!n.rendered());
        n.complete(true);
        assert!(n.rendered());
        assert!(!n.request());
    }
    #[test]
    fn init_or_render_failure_never_permits_stall_or_retry() {
        for during_render in [false, true] {
            let n = RebootNotice::new();
            if during_render {
                assert!(n.request());
                assert!(n.take());
            }
            n.complete(false);
            n.complete(true);
            assert!(!n.rendered());
            assert!(!n.request());
            assert!(!n.take());
        }
    }
}
