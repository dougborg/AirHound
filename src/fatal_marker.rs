//! Small versioned fatal-hook evidence; not a crash dump or a freeze detector.
//! A missing/invalid marker says nothing about whether a failure occurred.

pub const COMMIT: u32 = 0x4148_4641;
pub const VERSION: u32 = 1;
pub const PAYLOAD: [u32; 3] = [VERSION, !VERSION, !COMMIT];

pub fn valid(words: [u32; 4]) -> bool {
    words == [COMMIT, PAYLOAD[0], PAYLOAD[1], PAYLOAD[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_complete_current_marker() {
        let complete = [COMMIT, PAYLOAD[0], PAYLOAD[1], PAYLOAD[2]];
        assert!(valid(complete));
        assert!(!valid([0; 4]));
        for index in 0..4 {
            let mut corrupt = complete;
            corrupt[index] ^= 1;
            assert!(!valid(corrupt));
        }
        for written in 0..4 {
            let mut partial = [0; 4];
            partial[1..1 + written].copy_from_slice(&complete[1..1 + written]);
            assert!(!valid(partial));
        }
        let mut consumed = complete;
        consumed[0] = 0;
        assert!(!valid(consumed));
    }
}
