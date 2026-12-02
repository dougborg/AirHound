import unittest
from pathlib import Path
import zlib
from verify import Verifier


def marker(sequence, payload=b'', epoch=1, before=0, accepted=0, incomplete=0):
    header = (f'INFO - UARTCHK1 e={epoch:016x} s={sequence:08x} b={len(payload):08x} '
              f'r={payload.count(bytes([10])):08x} c={zlib.crc32(payload):08x} '
              f'p={before:08x} a={accepted:08x} i={incomplete:08x}').encode()
    return header + f' h={zlib.crc32(header):08x}\n'.encode()


class Tests(unittest.TestCase):
    def verify(self, raw):
        v = Verifier(); v.feed(raw); return v.summary()

    def test_actual_rust_encoded_golden(self):
        raw = Path(__file__).with_name('golden-wire.txt').read_bytes()
        result = self.verify(raw)
        self.assertTrue(result['passed'])
        self.assertEqual(result['verified_blocks'], 1)

    def test_every_chunk_boundary_is_identical(self):
        payload = b'{"x":1}\nINFO - multiline\ncontinuation\n'
        raw = marker(0) + payload + marker(1, payload)
        for boundary in range(len(raw) + 1):
            v = Verifier(); v.feed(raw[:boundary]); v.feed(raw[boundary:])
            self.assertTrue(v.summary()['passed'])
        v = Verifier()
        for byte in raw: v.feed(bytes([byte]))
        self.assertTrue(v.summary()['passed'])

    def test_drop_duplicate_reorder_and_normalization_fail(self):
        payload = b'{"x":1}\nINFO - log\n'
        for corrupted in [payload[1:], payload+payload, b'INFO - log\n{"x":1}\n', payload.replace(b':', b': ')]:
            r = self.verify(marker(0)+corrupted+marker(1,payload))
            self.assertIn('raw_block_mismatch',r['errors']); self.assertFalse(r['passed'])

    def test_missing_and_corrupt_markers_do_not_pass(self):
        payload=b'{}\n'
        raw=marker(0)+payload+payload+marker(2,payload)
        self.assertIn('checkpoint_discontinuity',self.verify(raw)['errors'])
        bad=marker(1,payload).replace(b' s=00000001',b' s=00000002')
        self.assertIn('invalid_checkpoint',self.verify(marker(0)+payload+bad)['errors'])

    def test_attach_and_trailing_fragments_are_not_validated(self):
        payload=b'{}\n'
        r=self.verify(b'attach fragment\n'+marker(5)+payload+marker(6,payload)+b'partial')
        self.assertEqual(r['verified_blocks'],1);self.assertEqual(r['leading_bytes_excluded'],16)
        self.assertEqual(r['trailing_bytes_unverified'],7);self.assertFalse(r['passed'])

    def test_missing_initial_anchor_or_leading_bytes_prevents_pass(self):
        payload=b'{}\n'
        suffix=self.verify(marker(5)+payload+marker(6,payload))
        self.assertEqual(suffix['verified_blocks'],1)
        self.assertIn('missing_initial_checkpoint',suffix['errors'])
        self.assertFalse(suffix['passed'])
        leading=self.verify(b'unverified\n'+marker(0)+payload+marker(1,payload))
        self.assertEqual(leading['verified_blocks'],1)
        self.assertFalse(leading['passed'])

    def test_producer_failure_and_epoch_change_fail(self):
        payload=b'{}\n'
        self.assertIn('producer_integrity_failure',self.verify(marker(0)+payload+marker(1,payload,incomplete=1))['errors'])
        self.assertIn('checkpoint_discontinuity',self.verify(marker(0)+payload+marker(0,epoch=2))['errors'])

    def test_oversized_input_memory_is_bounded(self):
        v=Verifier();v.feed(marker(0));v.feed(b'x'*10000)
        self.assertLessEqual(len(v.pending),1024);self.assertIn('oversized_line',v.summary()['errors'])

if __name__=='__main__':unittest.main()
