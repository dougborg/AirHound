import contextlib
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import patch
import zlib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
spec = importlib.util.spec_from_file_location('observe', HERE/'observe.py')
observe = importlib.util.module_from_spec(spec); spec.loader.exec_module(observe)

class Clock:
    value = 0
    def monotonic(self): return self.value
    def sleep(self, seconds): self.value += seconds

def marker(seq, data=b''):
    line = ('INFO - UARTCHK1 e=0000000000000001 s=%08x b=%08x r=%08x c=%08x p=00000000 a=00000000 i=00000000' % (seq,len(data),data.count(b'\n'),zlib.crc32(data))).encode()
    return line + (' h=%08x\n' % zlib.crc32(line)).encode()

class Tests(unittest.TestCase):
    def run_observer(self, fault=None, reset=False, continuity=False):
        clock = Clock(); events=[]
        if fault=='pulse_interrupt':
            def interrupted_sleep(seconds): raise KeyboardInterrupt()
            clock.sleep=interrupted_sleep
        @contextlib.contextmanager
        def lease(port):
            events.append('lease'); yield; events.append('release')
        real_module = observe.module
        def module(name,path):
            return types.SimpleNamespace(port_lease=lease) if name=='lease' else real_module(name,path)
        class Serial:
            def __init__(self,**kw): self.n=0
            def __setattr__(self,name,value):
                if name in ('rts','dtr') and value: events.append(name+'_true')
                if name=='rts' and not value: events.append('rts_false')
                object.__setattr__(self,name,value)
            def open(self):
                events.append('open')
                if fault=='open': raise OSError('synthetic')
            def close(self):
                events.append('close')
                if fault=='close': raise OSError('synthetic close')
            def read(self,n):
                clock.value += 50 if fault=='continuity_delayed' and self.n==1 else 10; self.n+=1
                if fault=='read': raise OSError('synthetic')
                if continuity:
                    if fault=='continuity_gap' and self.n>1: return b''
                    if fault=='continuity_boot': return b'partial\nINFO - AirHound v0.2.0 starting on m5stickc_plus2\n'
                    uptime=20 if fault=='continuity_regress' else 100+self.n*10
                    payload=json.dumps({'type':'status','board':'m5stickc_plus2','version':'0.2.0','uptime':uptime,'heap_free':1532,'scanning':True}).encode()+b'\n'+b'{"type":"wifi"}\n{"type":"ble","ts":1,"mac":"02:00:00:00:00:01","mfr":0,"rssi":-50,"name":"synthetic"}\nINFO - Output pool: closed=false timeout=0\nINFO - UART service: completed_overruns=0\nINFO - Serial output stats: log_drops=0 format_errors=0 write_errors=0\nINFO - Memory stats: internal_free=1532 external_free=2000000\nINFO - WiFi stats: rx=1 parsed=1 queue_drops=0 hop_errors=0 matches=0\n'
                    return (marker(20) if self.n==1 else b'')+payload+marker(20+self.n,payload)
                if fault in ('reset_ok','reset_badseq','reset_badversion','reset_priorfatal'):
                    version='0.1.1' if fault=='reset_badversion' else '0.2.0'
                    fatal='true' if fault=='reset_priorfatal' else 'false'
                    prefix=(b'\0'*15333+b'ROM unknown\n'+('INFO - Firmware evidence: revision=abc dirty=true reset_pro=Some(ExtPin) reset_app=None prior_fatal_hook='+fatal+'\n').encode()+('INFO - AirHound v'+version+' starting on m5stickc_plus2\n').encode()+b'INFO - PSRAM ready: bytes=2097152 tested=true observation_capacity=4096\n') if self.n==1 else b''
                    status=json.dumps({'type':'status','board':'m5stickc_plus2','version':version,'uptime':self.n*10,'heap_free':1532,'scanning':True}).encode()+b'\n'
                    payload=status+b'{"type":"wifi"}\n{"type":"ble","ts":1,"mac":"02:00:00:00:00:01","mfr":0,"rssi":-50,"name":"synthetic"}\nINFO - Output pool: closed=false timeout=0\nINFO - UART service: completed_overruns=0\nINFO - Serial output stats: log_drops=0 format_errors=0 write_errors=0\nINFO - Memory stats: internal_free=1532 external_free=2000000\nINFO - WiFi stats: rx=1 parsed=1 queue_drops=0 hop_errors=0 matches=0\n'
                    seq=5 if fault=='reset_badseq' else 0
                    return prefix+(marker(seq) if self.n==1 else b'')+payload+marker(self.n,payload)
                if fault in ('malformed_json', 'invalid_ble_fields', 'invalid_ble_utf8'):
                    payload = {
                        'malformed_json': b'{"type":"ble",broken}\n',
                        'invalid_ble_fields': b'{"type":"ble"}\n',
                        'invalid_ble_utf8': b'{"type":"ble","ts":1,"mac":"02:00:00:00:00:01","mfr":0,"rssi":-50,"name":"\xff"}\n',
                    }[fault]
                    return marker(1)+payload+marker(2,payload)
                if fault=='empty': return b''
                if fault=='boot': return b'partialprefix\nINFO - AirHound v0.1.1 starting on m5stickc_plus2\n'
                if fault=='panic': return b'ERROR - synthetic panic\n'
                if fault=='signal': raise KeyboardInterrupt()
                data=b'INFO - synthetic\n'
                if fault=='crc': return marker(1)+data+marker(2,b'wrong\n')
                return (marker(1) if self.n==1 else b'')+data+marker(self.n+1,data)
        def run(cmd,**kw):
            if cmd[0]=='/usr/sbin/lsof':
                self.assertIn('-X',cmd)
                return types.SimpleNamespace(returncode=1,stdout=b'',stderr=b'unrelated mount warning' if fault=='owner_warning' else b'')
            return types.SimpleNamespace(stdout=json.dumps({'active': fault=='active','storage_recovery':{'pending':False}}).encode())
        with tempfile.TemporaryDirectory() as temp:
            out=Path(temp)/'run'
            argv=['--source',str(ROOT),'--output',str(out),'--port','/dev/mock','--version','0.2.0','--seconds','60' if reset or continuity else '30','--service','fake','--socket','fake']
            if reset: argv+=['--reset']
            if continuity:
                preceding=Path(temp)/'preceding';preceding.mkdir()
                (preceding/'serial.raw').write_bytes(b'baseline')
                (preceding/'result.json').write_bytes(b'{}')
                baseline={'raw_sha256':hashlib.sha256(b'baseline').hexdigest(),'receipt_sha256':hashlib.sha256(b'{}').hexdigest(),'last_epoch':'0000000000000002' if fault=='continuity_epoch' else '0000000000000001','last_sequence':16,'last_reported_uptime':31}
                if fault=='continuity_hash': baseline['raw_sha256']='0'*64
                if fault=='continuity_receipt_hash': baseline['receipt_sha256']='0'*64
                (preceding/'offline-replay.json').write_text(json.dumps(baseline))
                argv+=['--continuity-from',str(preceding/'offline-replay.json')]
            with patch.object(observe,'module',module), patch.object(observe,'time',clock), patch.object(observe.subprocess,'run',run), patch.object(observe.signal,'signal'), patch.dict(sys.modules,{'serial':types.SimpleNamespace(Serial=Serial)}):
                code=observe.main(argv)
            receipt=json.loads((out/'result.json').read_text())
        self.assertEqual(receipt['state'],'terminal')
        if 'lease' in events: self.assertEqual(events[-1],'release')
        return code, receipt, events
    def test_continuity_no_reset_good(self):
        code,r,e=self.run_observer(continuity=True)
        self.assertEqual(code,0); self.assertTrue(r['anchored_blocks_passed'])
        self.assertFalse(r['passed']);self.assertNotIn('rts_true',e)
        self.assertEqual(r['reset_pulses_requested'],0)
    def test_continuity_delayed_full_batch_cannot_hide_gap(self):
        code,r,_=self.run_observer('continuity_delayed',continuity=True)
        self.assertEqual(code,1)
        self.assertTrue(any('periodic coverage missing' in e for e in r['errors']))
        self.assertGreater(r['raw_bytes_not_submitted_to_acquisition'],0)
        self.assertEqual(r['raw_bytes'],r['acquisition_input_bytes']+r['raw_bytes_not_submitted_to_acquisition'])
        self.assertGreater(r['raw_bytes'],r['verifier_input_bytes'])
    def test_continuity_wrong_epoch(self): self.assertEqual(self.run_observer('continuity_epoch',continuity=True)[0],1)
    def test_continuity_uptime_regression(self): self.assertEqual(self.run_observer('continuity_regress',continuity=True)[0],1)
    def test_continuity_periodic_gap(self): self.assertEqual(self.run_observer('continuity_gap',continuity=True)[0],1)
    def test_continuity_boot_rejected(self): self.assertEqual(self.run_observer('continuity_boot',continuity=True)[0],1)
    def test_continuity_bad_hash_prevents_open(self):
        code,r,e=self.run_observer('continuity_hash',continuity=True)
        self.assertEqual(code,1);self.assertNotIn('open',e)
    def test_continuity_bad_receipt_hash_prevents_lease_and_open(self):
        code,r,e=self.run_observer('continuity_receipt_hash',continuity=True)
        self.assertEqual(code,1)
        self.assertNotIn('lease',e); self.assertNotIn('open',e)
        self.assertTrue(any('baseline_receipt_hash_mismatch' in error for error in r['errors']))
    def test_reset_interrupt_deasserts_rts(self):
        code,r,events=self.run_observer('pulse_interrupt',reset=True)
        self.assertEqual(code,1)
        pos=events.index('rts_true')
        self.assertEqual(events[pos+1],'rts_false')
        self.assertEqual(events.count('rts_true'),1)
    def test_reset_success_unknown_prefix_not_whole_stream(self):
        code,r,events=self.run_observer('reset_ok',reset=True)
        self.assertEqual(code,0)
        self.assertTrue(r['startup_identity_seen']); self.assertTrue(r['anchored_blocks_passed'])
        self.assertFalse(r['whole_stream_passed']); self.assertFalse(r['passed'])
        self.assertEqual(events.count('rts_true'),1); self.assertNotIn('dtr_true',events)
        self.assertEqual(r['reset_pulses_requested'],1)
        self.assertTrue(r['checkpoint_acquisition']['requires_sequence_zero'])
        self.assertEqual(r['diagnostic_samples']['serial'][0]['write_errors'],0)
    def test_reset_nonzero_first_marker_rejected(self):
        code,r,_=self.run_observer('reset_badseq',reset=True)
        self.assertEqual(code,1)
        self.assertTrue(any('first_valid_checkpoint_not_sequence_zero' in x for x in r['errors']))
        self.assertTrue(r['firmware_evidence'])
    def test_reset_wrong_version_rejected(self): self.assertEqual(self.run_observer('reset_badversion',reset=True)[0],1)
    def test_reset_prior_fatal_retained(self):
        _,r,_=self.run_observer('reset_priorfatal',reset=True)
        self.assertTrue(r['firmware_evidence'][0]['prior_fatal_hook'])
    def test_large_nul_prefix_excluded_not_corruption(self):
        pattern=observe.module('verify_test',HERE/'verify.py').MARKER
        acquire=observe.CheckpointAcquisition(pattern)
        self.assertEqual(acquire.feed(b'\0'*15333),b'')
        suffix=acquire.feed(b'partial\n'+marker(123)+b'payload\n'+marker(124,b'payload\n'))
        strict=observe.module('verify_test2',HERE/'verify.py').Verifier()
        strict.feed(suffix)
        self.assertEqual(strict.verified_blocks,1)
        self.assertNotIn('oversized_line',strict.errors)
        self.assertFalse(strict.summary()['passed'])
        self.assertEqual(acquire.summary()['unknown_prefix_bytes'],15341)
        self.assertFalse(acquire.summary()['unknown_prefix_verified'])
    def test_prefix_bound(self):
        pattern=observe.module('verify_test',HERE/'verify.py').MARKER
        acquire=observe.CheckpointAcquisition(pattern)
        with self.assertRaisesRegex(ValueError,'prefix_limit'): acquire.feed(b'\0'*65536)
        self.assertFalse(acquire.acquired)
    def test_invalid_header_cannot_anchor(self):
        pattern=observe.module('verify_test',HERE/'verify.py').MARKER
        acquire=observe.CheckpointAcquisition(pattern)
        bad=marker(1).replace(b' h=',b' h=f',1)
        self.assertEqual(acquire.feed(bad),b'')
        self.assertFalse(acquire.acquired)
    def test_canonical_bad_header_crc_cannot_anchor(self):
        pattern=observe.module('verify_test',HERE/'verify.py').MARKER
        acquire=observe.CheckpointAcquisition(pattern)
        good=marker(1)
        bad=good[:-9]+(b'0' if good[-9:-8]!=b'0' else b'1')+good[-8:]
        self.assertIsNotNone(pattern.fullmatch(bad))
        self.assertEqual(acquire.feed(bad),b'')
        self.assertFalse(acquire.acquired)
        self.assertEqual(acquire.invalid_headers,1)
    def test_split_marker_and_postanchor_corruption(self):
        mod=observe.module('verify_test',HERE/'verify.py')
        acquire=observe.CheckpointAcquisition(mod.MARKER)
        anchor=marker(42)
        self.assertEqual(acquire.feed(anchor[:17]),b'')
        suffix=acquire.feed(anchor[17:]+b'bad\n'+marker(43,b'good\n'))
        strict=mod.Verifier(); strict.feed(suffix)
        self.assertIn('raw_block_mismatch',strict.errors)
    def test_passive_boundaries(self):
        code,r,e=self.run_observer()
        self.assertEqual(code,0); self.assertTrue(r['anchored_blocks_passed'])
        self.assertFalse(r['passed']); self.assertFalse(r['whole_stream_passed'])
        self.assertIn('missing_initial_checkpoint',r['integrity']['errors'])
        self.assertEqual(e,['lease','rts_false','open','close','release'])
        self.assertFalse(r['media_seen']['wifi'])
    def test_valid_crc_does_not_accept_malformed_records(self):
        for fault, failure in (('malformed_json', 'malformed JSON record'),
                               ('invalid_ble_fields', 'invalid BLE observation fields'),
                               ('invalid_ble_utf8', 'invalid UTF-8 BLE record')):
            with self.subTest(fault=fault):
                code, result, events = self.run_observer(fault)
                self.assertEqual(code, 1)
                self.assertTrue(result['anchored_blocks_passed'])
                self.assertFalse(result['bounded_observation_completed'])
                self.assertIn(failure, result['monitor']['failures'])
                self.assertEqual(events[-2:], ['close', 'release'])
    def test_passive_never_pulses(self):
        _,_,events=self.run_observer()
        self.assertNotIn('rts_true',events); self.assertNotIn('dtr_true',events)
    def test_unexpected_boot(self): self.assertEqual(self.run_observer('boot')[0],1)
    def test_close_failure_receipt(self):
        code,r,_=self.run_observer('close'); self.assertEqual(code,1)
        self.assertFalse(r['port_release_confirmed'])
    def test_empty_reports_missing(self):
        code,r,_=self.run_observer('empty')
        self.assertEqual(code,1); self.assertFalse(r['anchored_blocks_passed'])
        self.assertIn('no_valid_checkpoint_during_observation',r['errors'])
    def test_owner_query_warning_retained_and_blocks_open(self):
        code,r,e=self.run_observer('owner_warning')
        self.assertEqual(code,1);self.assertNotIn('open',e)
        self.assertEqual(r['ownership_query']['stderr'],'unrelated mount warning')
    def test_active_prevents_open(self):
        code,r,e=self.run_observer('active'); self.assertEqual(code,1); self.assertNotIn('open',e)
    def test_open_failure_terminal(self): self.assertEqual(self.run_observer('open')[0],1)
    def test_read_failure_terminal(self): self.assertEqual(self.run_observer('read')[0],1)
    def test_crc_failure_terminal(self): self.assertEqual(self.run_observer('crc')[0],1)
    def test_panic_failure_terminal(self): self.assertEqual(self.run_observer('panic')[0],1)
    def test_interrupt_terminal(self): self.assertEqual(self.run_observer('signal')[0],1)
    def test_reset_missing_startup_fails(self): self.assertEqual(self.run_observer('empty',reset=True)[0],1)

if __name__=='__main__': unittest.main()
