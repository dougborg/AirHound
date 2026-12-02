"""Offline raw-byte checkpoint verifier. Never opens devices or normalizes input."""
import re
import zlib

MARKER = re.compile(rb'INFO - UARTCHK1 e=([0-9a-f]{16}) s=([0-9a-f]{8}) b=([0-9a-f]{8}) r=([0-9a-f]{8}) c=([0-9a-f]{8}) p=([0-9a-f]{8}) a=([0-9a-f]{8}) i=([0-9a-f]{8}) h=([0-9a-f]{8})\n')


class Verifier:
    def __init__(self):
        self.pending = bytearray()
        self.anchor = None
        self.crc = self.bytes = self.records = self.verified_blocks = 0
        self.errors = set()
        self.leading_bytes = 0
        self.initial_anchor_seen = False
        self.overflow_line = False

    def _unanchor(self, error):
        self.errors.add(error)
        self.anchor = None
        self.crc = self.bytes = self.records = 0

    def feed(self, chunk):
        for byte in chunk:
            if self.overflow_line:
                if byte == 10:
                    self.overflow_line = False
                continue
            self.pending.append(byte)
            if len(self.pending) > 1024:
                self._unanchor('oversized_line')
                self.pending.clear()
                self.overflow_line = byte != 10
            elif byte == 10:
                self._line(bytes(self.pending))
                self.pending.clear()

    def _line(self, line):
        if line.startswith(b'INFO - UARTCHK1'):
            match = MARKER.fullmatch(line)
            if not match or zlib.crc32(line[:line.rfind(b' h=')]) != int(match[9], 16):
                self._unanchor('invalid_checkpoint')
                return
            epoch, sequence, size, records, crc, before, accepted, incomplete, _ = [int(x, 16) for x in match.groups()]
            if before or accepted or incomplete:
                self.errors.add('producer_integrity_failure')
            if self.anchor is not None:
                previous_epoch, previous_sequence = self.anchor
                if epoch != previous_epoch or previous_sequence == 0xffffffff or sequence != previous_sequence + 1:
                    self.errors.add('checkpoint_discontinuity')
                elif (size, records, crc) != (self.bytes, self.records, self.crc):
                    self.errors.add('raw_block_mismatch')
                else:
                    self.verified_blocks += 1
            elif sequence != 0:
                self.errors.add('missing_initial_checkpoint')
            elif size or records or crc:
                self.errors.add('invalid_initial_checkpoint')
            else:
                self.initial_anchor_seen = True
            self.anchor = (epoch, sequence)
            self.crc = self.bytes = self.records = 0
        elif self.anchor is None:
            self.leading_bytes += len(line)
        else:
            self.crc = zlib.crc32(line, self.crc)
            self.bytes += len(line)
            self.records += 1

    def summary(self):
        trailing = self.bytes + len(self.pending)
        return dict(verified_blocks=self.verified_blocks, errors=sorted(self.errors),
                    leading_bytes_excluded=self.leading_bytes, trailing_bytes_unverified=trailing,
                    initial_anchor_seen=self.initial_anchor_seen,
                    passed=bool(self.verified_blocks) and self.initial_anchor_seen
                    and not self.errors and not trailing and not self.leading_bytes,
                    scope='Exact host-received bytes versus producer accepted-byte checkpoints; UART and bridge are not distinguished')
