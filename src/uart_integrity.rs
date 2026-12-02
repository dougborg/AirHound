//! Experimental, allocation-free UART integrity accounting; never a transport repair.
//! CRC-32/ISO-HDLC covers exact bytes, including record delimiters.
use core::fmt::{self, Write};

#[derive(Clone, Copy, Debug)]
pub struct Crc32(u32);
impl Default for Crc32 {
    fn default() -> Self {
        Self(u32::MAX)
    }
}
impl Crc32 {
    pub fn update(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u32::from(*byte);
            for _ in 0..8 {
                self.0 = (self.0 >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(self.0 & 1)));
            }
        }
    }
    pub fn finish(self) -> u32 {
        !self.0
    }
}
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::default();
    crc.update(bytes);
    crc.finish()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Committed {
    pub crc: u32,
    pub length: u16,
}
impl Committed {
    pub fn new(bytes: &[u8]) -> Option<Self> {
        Some(Self {
            crc: crc32(bytes),
            length: bytes.len().try_into().ok()?,
        })
    }
    pub fn matches(self, bytes: &[u8]) -> bool {
        usize::from(self.length) == bytes.len() && self.crc == crc32(bytes)
    }
}

#[derive(Debug)]
pub struct Record {
    expected: Committed,
    accepted: u16,
    crc: Crc32,
}
impl Record {
    pub fn new(expected: Committed) -> Self {
        Self {
            expected,
            accepted: 0,
            crc: Crc32::default(),
        }
    }
    /// Called only after the FIFO reports a valid accepted prefix. Zero acceptance
    /// changes nothing. Invalid lengths are rejected before changing accounting.
    pub fn accept(&mut self, chunk: &[u8], accepted: usize) -> bool {
        let Some(bytes) = chunk.get(..accepted) else {
            return false;
        };
        let Ok(n) = u16::try_from(accepted) else {
            return false;
        };
        let Some(total) = self.accepted.checked_add(n) else {
            return false;
        };
        if total > self.expected.length {
            return false;
        }
        self.crc.update(bytes);
        self.accepted = total;
        true
    }
    pub fn complete_matches(&self) -> bool {
        self.accepted == self.expected.length && self.crc.finish() == self.expected.crc
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub before_mismatch: u32,
    pub accepted_mismatch: u32,
    pub incomplete: u32,
}
/// Fixed canonical checkpoint: header CRC protects every field before ` h=`.
/// Marker itself is excluded from payload CRC. The initial seq=0 marker anchors
/// a capture epoch; subsequent markers describe bytes since the prior marker.
pub const MARKER_BYTES: usize = 160;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub epoch: u64,
    pub sequence: u32,
    pub bytes: u32,
    pub records: u32,
    pub crc: u32,
    pub counters: Counters,
}
struct Buffer<'a> {
    bytes: &'a mut [u8],
    length: usize,
}
impl Write for Buffer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.length.checked_add(text.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.length..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.length = end;
        Ok(())
    }
}
impl Checkpoint {
    pub fn encode(self, output: &mut [u8]) -> Result<usize, fmt::Error> {
        let mut out = Buffer {
            bytes: output,
            length: 0,
        };
        write!(out, "INFO - UARTCHK1 e={:016x} s={:08x} b={:08x} r={:08x} c={:08x} p={:08x} a={:08x} i={:08x}",
            self.epoch, self.sequence, self.bytes, self.records, self.crc,
            self.counters.before_mismatch, self.counters.accepted_mismatch, self.counters.incomplete)?;
        let header_crc = crc32(&out.bytes[..out.length]);
        writeln!(out, " h={header_crc:08x}")?;
        Ok(out.length)
    }
}

#[derive(Debug)]
pub struct Block {
    epoch: u64,
    sequence: u32,
    bytes: u32,
    records: u32,
    crc: Crc32,
}
impl Block {
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            sequence: 0,
            bytes: 0,
            records: 0,
            crc: Crc32::default(),
        }
    }
    /// Includes observation/log bytes and recovered LF, excludes checkpoint bytes.
    pub fn accept(&mut self, chunk: &[u8], accepted: usize) -> bool {
        let Some(bytes) = chunk.get(..accepted) else {
            return false;
        };
        let Ok(n) = u32::try_from(accepted) else {
            return false;
        };
        let Some(total) = self.bytes.checked_add(n) else {
            return false;
        };
        let Ok(delimiters) = u32::try_from(bytes.iter().filter(|&&byte| byte == b'\n').count())
        else {
            return false;
        };
        let Some(records) = self.records.checked_add(delimiters) else {
            return false;
        };
        self.crc.update(bytes);
        self.bytes = total;
        self.records = records;
        true
    }
    pub fn checkpoint(&self, counters: Counters) -> Checkpoint {
        Checkpoint {
            epoch: self.epoch,
            sequence: self.sequence,
            bytes: self.bytes,
            records: self.records,
            crc: self.crc.finish(),
            counters,
        }
    }
    /// Advance only AFTER the full checkpoint was accepted. Never wrap/repeat.
    /// Exhaustion disables diagnostics; it must not create an apparently valid epoch.
    pub fn checkpoint_accepted(&mut self) -> bool {
        let Some(next) = self.sequence.checked_add(1) else {
            return false;
        };
        self.sequence = next;
        self.bytes = 0;
        self.records = 0;
        self.crc = Crc32::default();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rust_encoder_matches_shared_wire_golden() {
        let mut block = Block::new(1);
        let mut output = std::vec::Vec::new();
        let mut buffer = [0; MARKER_BYTES];
        let n = block
            .checkpoint(Counters::default())
            .encode(&mut buffer)
            .unwrap();
        output.extend_from_slice(&buffer[..n]);
        assert!(block.checkpoint_accepted());
        let payload = b"{}\nINFO - fixture\ncontinuation\n";
        assert!(block.accept(payload, payload.len()));
        output.extend_from_slice(payload);
        let n = block
            .checkpoint(Counters::default())
            .encode(&mut buffer)
            .unwrap();
        output.extend_from_slice(&buffer[..n]);
        assert_eq!(
            output,
            include_bytes!("../experiments/uart-integrity/golden-wire.txt")
        );
    }
    #[test]
    fn known_crc_and_all_chunk_partitions() {
        assert_eq!(crc32(b"123456789"), 0xcbf43926);
        for split in 0..=9 {
            let mut c = Crc32::default();
            c.update(&b"123456789"[..split]);
            c.update(&b"123456789"[split..]);
            assert_eq!(c.finish(), 0xcbf43926);
        }
    }
    #[test]
    fn commit_and_during_drain_mutation_are_distinct() {
        let committed = Committed::new(b"hello\n").unwrap();
        assert!(committed.matches(b"hello\n"));
        assert!(!committed.matches(b"jello\n"));
        assert!(!committed.matches(b"hello"));
        let mut record = Record::new(committed);
        assert!(record.accept(b"hel", 3));
        assert!(record.accept(b"Xo\n", 3));
        assert!(!record.complete_matches());
    }
    #[test]
    fn only_accepted_prefix_counts_and_invalid_progress_is_atomic() {
        let mut r = Record::new(Committed::new(b"hello\n").unwrap());
        assert!(r.accept(b"hello\n", 0));
        assert!(!r.accept(b"h", 2));
        assert!(r.accept(b"hello", 2));
        assert!(r.accept(b"llo\n", 4));
        assert!(r.complete_matches());
        assert!(!r.accept(b"x", 1));
        assert!(r.complete_matches());
    }
    #[test]
    fn partial_cancellation_is_not_full_record_success() {
        let mut r = Record::new(Committed::new(b"hello\n").unwrap());
        assert!(r.accept(b"he", 2));
        assert!(!r.complete_matches());
        let mut block = Block::new(7);
        assert!(block.accept(b"he", 2));
        assert!(block.accept(b"\n", 1));
        let checkpoint = block.checkpoint(Counters {
            incomplete: 1,
            ..Counters::default()
        });
        assert_eq!(checkpoint.crc, crc32(b"he\n"));
        assert_eq!(checkpoint.bytes, 3);
    }
    #[test]
    fn checkpoint_excludes_itself_and_preserves_logs() {
        let mut b = Block::new(7);
        let mut out = [0; MARKER_BYTES];
        let first = b.checkpoint(Counters::default()).encode(&mut out).unwrap();
        assert!(first <= MARKER_BYTES);
        assert!(b.checkpoint_accepted());
        for line in [b"{}\n".as_slice(), b"INFO - log\n"] {
            assert!(b.accept(line, line.len()));
        }
        let c = b.checkpoint(Counters::default());
        assert_eq!(c.sequence, 1);
        assert_eq!(c.records, 2);
        assert_eq!(c.crc, crc32(b"{}\nINFO - log\n"));
        assert!(c.encode(&mut [0; 2]).is_err());
    }
    #[test]
    fn sequence_and_count_exhaustion_do_not_wrap() {
        let mut b = Block::new(7);
        b.sequence = u32::MAX;
        assert!(!b.checkpoint_accepted());
        assert_eq!(b.sequence, u32::MAX);
        b.bytes = u32::MAX;
        assert!(!b.accept(b"x", 1));
        assert_eq!(b.bytes, u32::MAX);
        b.records = u32::MAX;
        assert!(!b.accept(b"\n", 1));
    }
}
