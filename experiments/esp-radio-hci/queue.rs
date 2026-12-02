#![cfg_attr(not(test), no_std)]
//! Allocation-free H4 ingress prototype; not wired into firmware.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Malformed,
    Oversized,
    ProtectedOverflow,
    ReaderBufferTooSmall,
    MixedReadMode,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Queued,
    AdvertisingRejected,
    Fault(Fault),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub queued_packets: u32,
    pub read_packets: u32,
    pub rejected_packets: u32,
    pub rejected_reports: u32,
    pub rejected_bytes: u32,
    pub high_bytes: usize,
    pub high_packets: usize,
}

/// Only valid legacy advertising reports can be rejected independently. Every
/// extended report is protected: even complete status may terminate a fragment
/// chain, so rejecting it without chain state can corrupt host reassembly. Unknown packet indicators are protected opaque data.
fn advertising_reports(data: &[u8]) -> Result<Option<u8>, Fault> {
    let Some(&kind) = data.first() else {
        return Err(Fault::Malformed);
    };
    match kind {
        4 => {
            if data.len() < 3 || data.len() != 3 + usize::from(data[2]) {
                return Err(Fault::Malformed);
            }
            if data[1] != 0x3e {
                return Ok(None);
            }
            if data.len() < 4 {
                return Err(Fault::Malformed);
            }
            let subevent = data[3];
            if subevent != 2 && subevent != 0x0d {
                return Ok(None);
            }
            if data.len() < 5 || data[4] == 0 {
                return Err(Fault::Malformed);
            }
            let count = data[4];
            let mut remaining = &data[5..];
            let mut complete = true;
            for _ in 0..count {
                let (header, length_offset, trailer) = if subevent == 2 {
                    (9, 8, 1)
                } else {
                    (24, 23, 0)
                };
                if remaining.len() < header {
                    return Err(Fault::Malformed);
                }
                if subevent == 2 {
                    if remaining[length_offset] > 31 {
                        return Err(Fault::Malformed);
                    }
                    // Unknown event/address semantics are protected, never lossy.
                    complete &= remaining[0] <= 4 && remaining[1] <= 3;
                }
                if subevent == 0x0d {
                    let event_type = u16::from_le_bytes([remaining[0], remaining[1]]);
                    complete &= event_type & !0x1f == 0;
                }
                let size = header + usize::from(remaining[length_offset]) + trailer;
                if remaining.len() < size {
                    return Err(Fault::Malformed);
                }
                remaining = &remaining[size..];
            }
            if !remaining.is_empty() {
                return Err(Fault::Malformed);
            }
            // A complete-status extended report may terminate a prior fragment
            // chain. Protect every extended report until admission is chain-aware.
            Ok((complete && subevent == 2).then_some(count))
        }
        2 | 5 => {
            if data.len() < 5 {
                return Err(Fault::Malformed);
            }
            let length = u16::from_le_bytes([data[3], data[4]]);
            let length = if kind == 5 { length & 0x3fff } else { length };
            if data.len() != 5 + usize::from(length) {
                return Err(Fault::Malformed);
            }
            Ok(None)
        }
        3 => {
            if data.len() < 4 || data.len() != 4 + usize::from(data[3]) {
                return Err(Fault::Malformed);
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

pub struct Queue<const B: usize, const N: usize> {
    bytes: [u8; B],
    lengths: [usize; N],
    read_byte: usize,
    used: usize,
    front: usize,
    count: usize,
    reserve_bytes: usize,
    reserve_packets: usize,
    partial_packet: bool,
    fault: Option<Fault>,
    stats: Stats,
}
impl<const B: usize, const N: usize> Queue<B, N> {
    #[cfg(test)]
    pub const fn new(reserve_bytes: usize, reserve_packets: usize) -> Self {
        assert!(B > 0 && N > 0 && reserve_bytes <= B && reserve_packets <= N);
        Self {
            bytes: [0; B],
            lengths: [0; N],
            read_byte: 0,
            used: 0,
            front: 0,
            count: 0,
            reserve_bytes,
            reserve_packets,
            partial_packet: false,
            fault: None,
            stats: Stats {
                queued_packets: 0,
                read_packets: 0,
                rejected_packets: 0,
                rejected_reports: 0,
                rejected_bytes: 0,
                high_bytes: 0,
                high_packets: 0,
            },
        }
    }
    /// Initialize an exclusively owned, correctly aligned arena without a large
    /// temporary. Caller must provide size_of::<Self>() writable bytes.
    pub unsafe fn init_in_place(ptr: *mut Self, reserve_bytes: usize, reserve_packets: usize) {
        assert!(B > 0 && N > 0 && reserve_bytes <= B && reserve_packets <= N);
        unsafe {
            core::ptr::addr_of_mut!((*ptr).bytes).write_bytes(0, 1);
            core::ptr::addr_of_mut!((*ptr).lengths).write_bytes(0, 1);
            core::ptr::addr_of_mut!((*ptr).read_byte).write(0);
            core::ptr::addr_of_mut!((*ptr).used).write(0);
            core::ptr::addr_of_mut!((*ptr).front).write(0);
            core::ptr::addr_of_mut!((*ptr).count).write(0);
            core::ptr::addr_of_mut!((*ptr).reserve_bytes).write(reserve_bytes);
            core::ptr::addr_of_mut!((*ptr).reserve_packets).write(reserve_packets);
            core::ptr::addr_of_mut!((*ptr).partial_packet).write(false);
            core::ptr::addr_of_mut!((*ptr).fault).write(None);
            core::ptr::addr_of_mut!((*ptr).stats).write(Stats::default());
        }
    }
    pub fn reset(&mut self) {
        self.read_byte = 0;
        self.used = 0;
        self.front = 0;
        self.count = 0;
        self.partial_packet = false;
        self.fault = None;
        self.stats = Stats::default();
    }
    fn fail(&mut self, fault: Fault) -> Admission {
        self.fault = Some(fault);
        Admission::Fault(fault)
    }
    pub fn push(&mut self, data: &[u8]) -> Admission {
        if let Some(fault) = self.fault {
            return Admission::Fault(fault);
        }
        let reports = match advertising_reports(data) {
            Ok(v) => v,
            Err(e) => return self.fail(e),
        };
        if data.len() > B {
            return self.fail(Fault::Oversized);
        }
        if let Some(reports) = reports {
            if data.len() > B - self.reserve_bytes - self.used.min(B - self.reserve_bytes)
                || self.count >= N - self.reserve_packets
            {
                self.stats.rejected_packets = self.stats.rejected_packets.saturating_add(1);
                self.stats.rejected_reports = self
                    .stats
                    .rejected_reports
                    .saturating_add(u32::from(reports));
                self.stats.rejected_bytes =
                    self.stats.rejected_bytes.saturating_add(data.len() as u32);
                return Admission::AdvertisingRejected;
            }
        }
        if data.len() > B - self.used || self.count == N {
            return self.fail(Fault::ProtectedOverflow);
        }
        let tail = (self.read_byte + self.used) % B;
        for (offset, byte) in data.iter().enumerate() {
            self.bytes[(tail + offset) % B] = *byte
        }
        self.lengths[(self.front + self.count) % N] = data.len();
        self.count += 1;
        self.used += data.len();
        self.stats.queued_packets = self.stats.queued_packets.saturating_add(1);
        self.stats.high_bytes = self.stats.high_bytes.max(self.used);
        self.stats.high_packets = self.stats.high_packets.max(self.count);
        Admission::Queued
    }
    /// Stream read retains a packet cursor without allocating a second Vec.
    pub fn read(&mut self, output: &mut [u8]) -> Result<usize, Fault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        if self.count == 0 {
            return Ok(0);
        }
        let len = self.lengths[self.front].min(output.len());
        for (offset, byte) in output[..len].iter_mut().enumerate() {
            *byte = self.bytes[(self.read_byte + offset) % B]
        }
        self.read_byte = (self.read_byte + len) % B;
        self.used -= len;
        self.lengths[self.front] -= len;
        if len != 0 {
            self.partial_packet = self.lengths[self.front] != 0;
        }
        if self.lengths[self.front] == 0 {
            self.front = (self.front + 1) % N;
            self.count -= 1;
            self.stats.read_packets = self.stats.read_packets.saturating_add(1);
        }
        Ok(len)
    }
    pub fn read_packet(&mut self, output: &mut [u8]) -> Result<usize, Fault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        if self.partial_packet {
            self.fault = Some(Fault::MixedReadMode);
            return Err(Fault::MixedReadMode);
        }
        if self.count > 0 && output.len() < self.lengths[self.front] {
            self.fault = Some(Fault::ReaderBufferTooSmall);
            return Err(Fault::ReaderBufferTooSmall);
        }
        self.read(output)
    }
    pub fn fault(&self) -> Option<Fault> {
        self.fault
    }
    pub fn latch_fault(&mut self, fault: Fault) {
        if self.fault.is_none() {
            self.fault = Some(fault);
        }
    }
    pub fn ready(&self) -> bool {
        self.fault.is_some() || self.count != 0
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn occupancy(&self) -> (usize, usize) {
        (self.used, self.count)
    }
}

/// Reserve once before controller callbacks exist. The allocator must return
/// null or exclusive, aligned storage of the requested size retained forever.
/// Existing arenas may only be reset after prior controller teardown excludes
/// callbacks. This function never frees published storage.
pub unsafe fn prepare_arena<const B: usize, const N: usize>(
    existing: *mut Queue<B, N>,
    allocate: impl FnOnce(usize) -> *mut u8,
    reserve_bytes: usize,
    reserve_packets: usize,
) -> Option<*mut Queue<B, N>> {
    if !existing.is_null() {
        unsafe {
            (&mut *existing).reset();
        }
        return Some(existing);
    }
    let pointer = allocate(core::mem::size_of::<Queue<B, N>>()).cast::<Queue<B, N>>();
    if pointer.is_null() {
        return None;
    }
    unsafe {
        Queue::init_in_place(pointer, reserve_bytes, reserve_packets);
    }
    Some(pointer)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn adv() -> Vec<u8> {
        vec![4, 0x3e, 12, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 200]
    }
    fn extended(status: u8) -> Vec<u8> {
        let mut data = vec![4, 0x3e, 26, 0x0d, 1];
        data.extend_from_slice(&[0; 24]);
        data[5] = status;
        data
    }
    #[test]
    fn reports_classified_exactly_and_fragments_protected() {
        assert_eq!(advertising_reports(&adv()), Ok(Some(1)));
        assert_eq!(advertising_reports(&extended(0)), Ok(None));
        for status in [0x20, 0x40, 0x60, 0x80] {
            assert_eq!(advertising_reports(&extended(status)), Ok(None));
        }
        for mut data in [adv(), extended(0)] {
            data.push(0);
            assert_eq!(advertising_reports(&data), Err(Fault::Malformed));
            data[2] += 1;
            assert_eq!(advertising_reports(&data), Err(Fault::Malformed));
        }
        assert_eq!(advertising_reports(&[4, 0x0e, 1, 0]), Ok(None));
        assert_eq!(advertising_reports(&[2, 0, 0, 1, 0, 8]), Ok(None));
    }
    #[test]
    fn advertising_saturation_preserves_control_fifo_and_reserve() {
        let mut q = Queue::<64, 4>::new(32, 2);
        let ad = adv();
        assert_eq!(q.push(&ad), Admission::Queued);
        assert_eq!(q.push(&ad), Admission::Queued);
        assert_eq!(q.push(&ad), Admission::AdvertisingRejected);
        let complete = [4, 0x0e, 1, 9];
        let acl = [2, 0, 0, 1, 0, 7];
        assert_eq!(q.push(&complete), Admission::Queued);
        assert_eq!(q.push(&acl), Admission::Queued);
        let mut out = [0; 64];
        for expected in [ad.as_slice(), ad.as_slice(), &complete, &acl] {
            let n = q.read(&mut out).unwrap();
            assert_eq!(&out[..n], expected);
        }
        assert_eq!(q.occupancy(), (0, 0));
        assert!(!q.ready());
        assert_eq!(q.stats().rejected_packets, 1);
        assert_eq!(q.stats().rejected_reports, 1);
    }
    #[test]
    fn protected_overflow_is_sticky_not_silent_packet_loss() {
        let mut q = Queue::<8, 2>::new(4, 1);
        let control = [4, 0x0f, 1, 0];
        assert_eq!(q.push(&control), Admission::Queued);
        assert_eq!(q.push(&control), Admission::Queued);
        assert_eq!(q.push(&control), Admission::Fault(Fault::ProtectedOverflow));
        assert!(q.ready());
        assert_eq!(q.read(&mut [0; 8]), Err(Fault::ProtectedOverflow));
        assert_eq!(q.push(&adv()), Admission::Fault(Fault::ProtectedOverflow));
    }
    #[test]
    fn malformed_and_oversized_packets_do_not_get_advertising_drop_treatment() {
        let mut q = Queue::<8, 2>::new(0, 0);
        assert_eq!(q.push(&[4, 0x3e, 2, 2]), Admission::Fault(Fault::Malformed));
        let mut q = Queue::<8, 2>::new(0, 0);
        assert_eq!(q.push(&adv()), Admission::Fault(Fault::Oversized));
    }
    #[test]
    fn partial_reads_wrap_and_preserve_packet_order_without_allocations() {
        let mut q = Queue::<19, 4>::new(0, 0);
        let control = [4, 0xff, 3, 7, 8, 9];
        for _ in 0..50 {
            assert_eq!(q.push(&control), Admission::Queued);
            let mut first = [0; 2];
            assert_eq!(q.read(&mut first), Ok(2));
            assert_eq!(first, [4, 0xff]);
            assert_eq!(q.push(&control), Admission::Queued);
            let mut rest = [0; 16];
            assert_eq!(q.read(&mut rest), Ok(4));
            assert_eq!(&rest[..4], &control[2..]);
            assert_eq!(q.read(&mut rest), Ok(6));
            assert_eq!(&rest[..6], &control);
            assert_eq!(q.occupancy(), (0, 0));
        }
        assert_eq!(q.stats().read_packets, 100);
    }
    #[test]
    fn multi_report_events_account_every_rejected_report() {
        let one = adv();
        let mut multi = vec![4, 0x3e, 22, 2, 2];
        multi.extend_from_slice(&one[5..]);
        multi.extend_from_slice(&one[5..]);
        assert_eq!(advertising_reports(&multi), Ok(Some(2)));
        let mut q = Queue::<64, 4>::new(48, 1);
        assert_eq!(q.push(&multi), Admission::AdvertisingRejected);
        assert_eq!(q.stats().rejected_reports, 2);
        assert_eq!(q.stats().rejected_bytes, 25);
        q.stats.rejected_packets = u32::MAX;
        q.stats.rejected_reports = u32::MAX;
        q.stats.rejected_bytes = u32::MAX;
        assert_eq!(q.push(&multi), Admission::AdvertisingRejected);
        assert_eq!(q.stats().rejected_packets, u32::MAX);
        assert_eq!(q.stats().rejected_reports, u32::MAX);
        assert_eq!(q.stats().rejected_bytes, u32::MAX);
    }
    #[test]
    fn deterministic_operations_match_fifo_model_across_many_wraps() {
        use std::collections::VecDeque;
        let mut q = Queue::<97, 9>::new(24, 2);
        let mut model: VecDeque<Vec<u8>> = VecDeque::new();
        let mut state = 12345u32;
        for step in 0..5000 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            if state & 1 == 0 && q.occupancy().0 < 59 && q.occupancy().1 < 6 {
                let packet = if step % 3 == 0 {
                    adv()
                } else {
                    vec![4, 0xff, 3, step as u8, 7, 8]
                };
                assert_eq!(q.push(&packet), Admission::Queued);
                model.push_back(packet);
            } else {
                let mut output = [0; 7];
                let capacity = (state as usize % 7) + 1;
                let n = q.read(&mut output[..capacity]).unwrap();
                if let Some(front) = model.front_mut() {
                    let expected = capacity.min(front.len());
                    assert_eq!(n, expected);
                    assert_eq!(&output[..n], &front[..n]);
                    front.drain(..n);
                    if front.is_empty() {
                        model.pop_front();
                    }
                } else {
                    assert_eq!(n, 0);
                }
            }
            assert_eq!(
                q.occupancy(),
                (model.iter().map(Vec::len).sum(), model.len())
            );
        }
    }
    #[test]
    fn legacy_reserved_semantics_protected_and_oversize_data_faults() {
        let mut data = adv();
        data[5] = 5;
        assert_eq!(advertising_reports(&data), Ok(None));
        data = adv();
        data[6] = 255;
        assert_eq!(advertising_reports(&data), Ok(None));
        data = adv();
        data[13] = 32;
        data[2] += 32;
        data.splice(14..14, [0; 32]);
        assert_eq!(advertising_reports(&data), Err(Fault::Malformed));
    }
    #[test]
    fn empty_read_and_fault_after_partial_packet_preserve_error() {
        let mut q = Queue::<32, 4>::new(0, 0);
        let data = adv();
        assert_eq!(q.push(&data), Admission::Queued);
        assert_eq!(q.read(&mut []), Ok(0));
        assert_eq!(q.occupancy(), (15, 1));
        assert_eq!(q.read(&mut [0; 2]), Ok(2));
        q.latch_fault(Fault::Malformed);
        assert_eq!(q.read(&mut [0; 32]), Err(Fault::Malformed));
        assert_eq!(q.occupancy(), (13, 1));
        let mut q = Queue::<32, 4>::new(0, 0);
        q.push(&data);
        assert_eq!(q.read_packet(&mut [0; 2]), Err(Fault::ReaderBufferTooSmall));
        assert_eq!(q.occupancy(), (15, 1));
    }
    #[test]
    fn arena_failure_initialization_and_reuse_are_causal() {
        use core::mem::MaybeUninit;
        let mut storage = MaybeUninit::<Queue<64, 4>>::uninit();
        let failed = unsafe {
            prepare_arena::<64, 4>(core::ptr::null_mut(), |_| core::ptr::null_mut(), 32, 2)
        };
        assert!(failed.is_none());
        let pointer = unsafe {
            prepare_arena::<64, 4>(
                core::ptr::null_mut(),
                |size| {
                    assert_eq!(size, core::mem::size_of::<Queue<64, 4>>());
                    storage.as_mut_ptr().cast()
                },
                32,
                2,
            )
            .unwrap()
        };
        let queue = unsafe { &mut *pointer };
        assert_eq!(queue.occupancy(), (0, 0));
        assert_eq!(queue.stats(), Stats::default());
        queue.push(&adv());
        queue.read(&mut [0; 2]).unwrap();
        queue.latch_fault(Fault::Malformed);
        let same = unsafe {
            prepare_arena(pointer, |_| panic!("reuse must not allocate"), 32, 2).unwrap()
        };
        assert_eq!(same, pointer);
        let queue = unsafe { &mut *same };
        assert_eq!(queue.fault(), None);
        assert_eq!(queue.occupancy(), (0, 0));
        queue.push(&adv());
        let mut full = [0; 64];
        assert_eq!(queue.read_packet(&mut full), Ok(15));
    }
    #[test]
    fn switching_to_packet_reads_mid_packet_is_terminal() {
        let mut queue = Queue::<64, 4>::new(0, 0);
        queue.push(&adv());
        queue.read(&mut [0; 2]).unwrap();
        assert_eq!(queue.read_packet(&mut [0; 64]), Err(Fault::MixedReadMode));
    }
}
