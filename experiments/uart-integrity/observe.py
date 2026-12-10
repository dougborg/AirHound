#!/usr/bin/env python3
"""Bounded physical diagnostic; use only after separate ownership/artifact review."""
import argparse, hashlib, importlib.util, json, os, signal, time, subprocess, zlib, re
from contextlib import ExitStack
from pathlib import Path

def module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    obj = importlib.util.module_from_spec(spec); spec.loader.exec_module(obj)
    return obj

def receipt(path, data):
    temp = path.with_suffix('.tmp')
    with open(temp, 'w') as f:
        json.dump(data, f, indent=2); f.write('\n'); f.flush(); os.fsync(f.fileno())
    os.replace(temp, path)

class CheckpointAcquisition:
    """Retain an unknown attach prefix until a complete header-CRC-valid marker.

    This does not alter the strict verifier. Only the explicitly identified suffix
    is supplied to it; the complete original stream remains in serial.raw.
    """
    LIMIT = 64 * 1024

    def __init__(self, marker_pattern, require_initial=False, continuity=None):
        self.pattern = marker_pattern
        self.require_initial = require_initial
        self.continuity = continuity
        self.first_candidate = None
        self.pending = bytearray()
        self.acquired = False
        self.prefix_bytes = 0
        self.prefix_sha256 = None
        self.invalid_headers = 0
        self._counted_invalid_offsets = set()

    def feed(self, data):
        if self.acquired:
            return data
        self.pending.extend(data)
        # Initial attachment fragment is unknown; subsequent complete lines may
        # still prove an unexpected startup or fatal error before any checkpoint.
        for line in bytes(self.pending).split(b'\n')[1:-1]:
            if not self.require_initial and b'AirHound v' in line and b'starting on' in line:
                raise ValueError('unexpected_boot_during_checkpoint_acquisition')
            if re.search(rb'panicked at|Guru Meditation|abort\(\)|memory allocation of .* failed|ERROR -', line):
                raise ValueError('fatal_firmware_evidence_before_checkpoint')
        for match in self.pattern.finditer(bytes(self.pending)):
            if match.start() and self.pending[match.start()-1] != 10:
                continue
            if match.end() > self.LIMIT:
                break
            marker = match.group()
            if zlib.crc32(marker[:marker.rfind(b' h=')]) != int(match[9], 16):
                if match.start() not in self._counted_invalid_offsets:
                    self.invalid_headers += 1
                    self._counted_invalid_offsets.add(match.start())
                continue
            self.first_candidate = {'epoch': match[1].decode(), 'sequence': int(match[2],16)}
            if self.continuity and (match[1].decode() != self.continuity['last_epoch'] or int(match[2],16) <= self.continuity['last_sequence']):
                raise ValueError('checkpoint_generation_or_sequence_does_not_continue_baseline')
            if self.require_initial and int(match[2], 16) != 0:
                raise ValueError('first_valid_checkpoint_not_sequence_zero')
            prefix = bytes(self.pending[:match.start()])
            self.prefix_bytes = len(prefix)
            self.prefix_sha256 = hashlib.sha256(prefix).hexdigest()
            self.acquired = True
            suffix = bytes(self.pending[match.start():])
            self.pending.clear()
            return suffix
        if len(self.pending) >= self.LIMIT:
            raise ValueError('checkpoint_acquisition_prefix_limit_without_valid_marker')
        return b''

    def summary(self):
        prefix = bytes(self.pending)
        return {'checkpoint_acquired': self.acquired,
                'unknown_prefix_bytes': self.prefix_bytes if self.acquired else len(prefix),
                'unknown_prefix_sha256': self.prefix_sha256 if self.acquired else hashlib.sha256(prefix).hexdigest(),
                'invalid_preanchor_header_count': self.invalid_headers,
                'limit_bytes': self.LIMIT,
                'unknown_prefix_verified': False,
                'requires_sequence_zero': self.require_initial, 'first_valid_header': self.first_candidate,
                'scope': 'Unknown prefix retained in serial.raw and excluded from strict suffix verifier; complete boot text monitored separately for reset comparison'}

def main(argv=None):
    p = argparse.ArgumentParser()
    p.add_argument('--source', required=True, type=Path)
    p.add_argument('--output', required=True, type=Path)
    p.add_argument('--provenance', type=Path)
    p.add_argument('--continuity-from', type=Path, help='Pinned preceding offline-replay.json; no reset permitted')
    p.add_argument('--reset', action='store_true', help='Explicit fresh boot; default only attaches')
    p.add_argument('--port', required=True)
    p.add_argument('--service', required=True, type=Path)
    p.add_argument('--socket', required=True, type=Path)
    p.add_argument('--version', required=True)
    p.add_argument('--seconds', type=int, default=60)
    a = p.parse_args(argv)
    if not 30 <= a.seconds <= 1200: p.error('duration must be 30..1200 seconds')
    if a.reset and a.continuity_from: p.error('continuity comparison forbids reset')
    if a.reset and a.seconds < 60: p.error('fresh boot requires at least60seconds')
    os.umask(0o077); a.output.mkdir(parents=True, exist_ok=False)
    result = {'schema_version': 1, 'state': 'preflight', 'passed': False,
              'errors': [], 'physical_scope': 'Bounded UART comparison only; manual pre-reset state unknown, controls/RF loss/endurance excluded',
              'reset_pulses_requested': 0, 'firmware_evidence': [], 'diagnostic_samples': {},
              'startup_identity_seen': False}
    receipt(a.output/'result.json', result)
    lease = ExitStack()
    port = None; started = time.monotonic(); total = 0; digest = hashlib.sha256()
    acquisition = None
    continuity = None
    last_block_progress = 0
    acquisition_input_bytes = verifier_input_bytes = 0
    monitor = verifier = None; pending = bytearray(); samples = {}; last_media = {}
    def interrupted(signum, frame): raise RuntimeError('signal_'+str(signum))
    signal.signal(signal.SIGTERM, interrupted); signal.signal(signal.SIGINT, interrupted)
    try:
        result['provenance'] = json.loads(a.provenance.read_text()) if a.provenance else {'binary_identity': 'unknown; reported identity only'}
        if a.continuity_from:
            continuity = json.loads(a.continuity_from.read_text())
            preceding = a.continuity_from.parent
            baseline_raw = preceding/'serial.raw'
            if baseline_raw.stat().st_size > 64*1024*1024: raise ValueError('baseline_raw_too_large')
            if hashlib.sha256(baseline_raw.read_bytes()).hexdigest() != continuity.get('raw_sha256'):
                raise ValueError('baseline_raw_hash_mismatch')
            if hashlib.sha256((preceding/'result.json').read_bytes()).hexdigest() != continuity.get('receipt_sha256'):
                raise ValueError('baseline_receipt_hash_mismatch')
            if not re.fullmatch('[0-9a-f]{16}', continuity.get('last_epoch','')) or type(continuity.get('last_sequence')) is not int or not 0 <= continuity['last_sequence'] < 0xffffffff or type(continuity.get('last_reported_uptime')) is not int or continuity['last_reported_uptime'] < 0:
                raise ValueError('invalid_continuity_baseline')
            result['continuity_baseline'] = {key: continuity[key] for key in ('raw_sha256','receipt_sha256','last_epoch','last_sequence','last_reported_uptime')}
            result['continuity_scope'] = 'Reported epoch/sequence/uptime only; gap between captures unobserved; epoch not globally unique; binary identity unknown'
        result['reset_requested'] = a.reset
        result['mode'] = 'fresh_boot_comparison' if a.reset else ('continuity_observation' if continuity else 'passive_attach')
        lease.enter_context(module('lease', a.source/'scripts/sniffle-source.py').port_lease(a.port))
        status = subprocess.run([str(a.service), 'client', '--socket', str(a.socket), 'capture-status'], check=True, capture_output=True, timeout=5)
        status = json.loads(status.stdout)
        if status.get('active') is not False or status.get('storage_recovery', {}).get('pending') is not False:
            raise ValueError('service not confirmed idle and recovery-free')
        aliases = [a.port]
        if a.port.startswith('/dev/cu.'): aliases.append('/dev/tty.'+a.port[len('/dev/cu.'):])
        elif a.port.startswith('/dev/tty.'): aliases.append('/dev/cu.'+a.port[len('/dev/tty.'):])
        owners = subprocess.run(['/usr/sbin/lsof', '-X', '-t', *aliases], capture_output=True, timeout=5)
        result['ownership_query'] = {'scope': 'open file descriptors only, both serial aliases', 'returncode': owners.returncode,
                                     'stdout': owners.stdout.decode('utf-8','replace')[:4096],
                                     'stderr': owners.stderr.decode('utf-8','replace')[:4096]}
        if owners.returncode != 1 or owners.stdout or owners.stderr:
            raise ValueError('serial owner check not clear')
        result['idle_confirmed'] = True
        monitor_module = module('monitor', a.source/'scripts/monitor-firmware.py')
        module_ansi = monitor_module.ANSI
        monitor = monitor_module.Monitor('m5stickc_plus2', a.version, False)
        verify_module = module('verify', a.source/'experiments/uart-integrity/verify.py')
        verifier = verify_module.Verifier()
        acquisition = CheckpointAcquisition(verify_module.MARKER, require_initial=a.reset, continuity=continuity)
        import serial
        port = serial.Serial(port=None, baudrate=460800, timeout=0.25, exclusive=True)
        port.dtr = False; port.rts = False; port.port = a.port
        with open(a.output/'serial.raw', 'xb') as raw:
            port.open()
            if a.reset:
                port.dtr = False; port.rts = True
                result['reset_pulses_requested'] = 1
                try: time.sleep(0.1)
                finally: port.rts = False
            started = time.monotonic(); result['state'] = 'observing'
            receipt(a.output/'result.json', result)
            while time.monotonic()-started < a.seconds:
                data = port.read(4096); elapsed = time.monotonic()-started
                if total+len(data) > 64*1024*1024: raise ValueError('64MiB bound exceeded')
                raw.write(data); raw.flush(); total += len(data); digest.update(data)
                # Check prior deadlines before a delayed batch can refresh them.
                if continuity:
                    for name in ('status','pool','uart','serial','memory','wifi_stats'):
                        if elapsed-(samples.get(name) or [0])[-1] > 45:
                            raise ValueError('periodic coverage missing: '+name)
                    if elapsed-last_block_progress > 45: raise ValueError('checkpoint_coverage_gap')
                    for kind in ('wifi','ble'):
                        if elapsed-last_media.get(kind,0) > 45: raise ValueError('media_coverage_gap_'+kind)
                acquisition_error = None
                try:
                    acquisition_input_bytes += len(data)
                    qualified = acquisition.feed(data) if acquisition is not None else data
                except ValueError as error:
                    acquisition_error = error
                    qualified = b''
                previous_blocks = verifier.verified_blocks
                verifier_input_bytes += len(qualified)
                verifier.feed(qualified)
                if verifier.verified_blocks > previous_blocks: last_block_progress = elapsed
                pending.extend(data if a.reset else qualified)
                while b'\n' in pending:
                    line, _, rest = pending.partition(b'\n'); pending = bytearray(rest)
                    if len(line) > 65536: raise ValueError('monitor line bound exceeded')
                    if a.reset:
                        stripped = line.lstrip(b'\0')
                        result['leading_nuls_excluded_from_monitor'] = result.get('leading_nuls_excluded_from_monitor', 0) + len(line)-len(stripped)
                        line = stripped
                    if re.search(rb'panicked at|Guru Meditation|abort\(\)|memory allocation of .* failed|ERROR -', line):
                        raise ValueError('fatal_firmware_evidence')
                    clean = module_ansi.sub('', line.decode('utf-8', 'replace')).strip()
                    if 'AirHound v' in clean and 'starting on' in clean:
                        expected = 'INFO - AirHound v'+a.version+' starting on m5stickc_plus2'
                        if clean != expected: raise ValueError('unexpected_startup_identity')
                        result['startup_identity_seen'] = True
                    evidence = re.fullmatch(r'INFO - Firmware evidence: revision=(\S+) dirty=(\S+) reset_pro=(.*?) reset_app=(.*?) prior_fatal_hook=(true|false)', clean)
                    if evidence:
                        fields = dict(zip(('revision','dirty','reset_pro','reset_app','prior_fatal_hook'), evidence.groups()))
                        fields['prior_fatal_hook'] = fields['prior_fatal_hook']=='true'
                        result['firmware_evidence'].append(fields)
                    before = dict(monitor.types); nstatus = len(monitor.statuses)
                    monitor.line(line)
                    if len(monitor.statuses)>nstatus:
                        samples.setdefault('status', []).append(elapsed)
                        if continuity:
                            previous_uptime = monitor.statuses[-2]['uptime'] if nstatus else continuity['last_reported_uptime']
                            if monitor.statuses[-1]['uptime'] <= previous_uptime:
                                raise ValueError('reported_uptime_did_not_advance')
                    for kind in ('wifi','ble'):
                        if monitor.types[kind] > before.get(kind,0): last_media[kind] = elapsed
                    for name, marker in [('pool', b'INFO - Output pool:'), ('uart', b'INFO - UART service:'), ('serial', b'INFO - Serial output stats:'), ('memory', b'INFO - Memory stats:'), ('wifi_stats', b'INFO - WiFi stats:')]:
                        if line.startswith(marker):
                            samples.setdefault(name, []).append(elapsed)
                            fields = {}
                            for field in line[len(marker):].strip().split():
                                key, sep, value = field.partition(b'=')
                                if not sep or not re.fullmatch(rb'[a-z_]+', key) or not re.fullmatch(rb'[0-9]+|true|false',value):
                                    raise ValueError('invalid_typed_diagnostic_'+name)
                                fields[key.decode()] = (value==b'true') if value in (b'true',b'false') else int(value)
                            result['diagnostic_samples'].setdefault(name, []).append(fields)
                            with open(a.output/'diagnostics.txt', 'ab') as diag: diag.write(line+b'\n')
                    integrity_errors = verifier.errors - ({'missing_initial_checkpoint'} if not a.reset else set())
                    if not a.reset and monitor.boots:
                        raise ValueError('unexpected_boot_during_passive_attach')
                    if monitor.failures or monitor.boots>1 or integrity_errors:
                        raise ValueError('fatal firmware or integrity evidence')
                if acquisition_error is not None: raise acquisition_error
                if len(pending)>65536: raise ValueError('unterminated monitor line bound exceeded')
                if a.reset and elapsed>45 and (monitor.boots!=1 or not result['startup_identity_seen'] or not verifier.initial_anchor_seen or not monitor.statuses):
                    raise ValueError('startup identity not established within45s')
                for name in ('status','pool','uart','serial','memory','wifi_stats'):
                    if (a.reset or continuity) and elapsed - (samples.get(name) or [0])[-1] > 45:
                        raise ValueError('periodic coverage missing: '+name)
                # Coverage is qualified only while each medium continues advancing.
                if continuity:
                    if elapsed-last_block_progress > 45: raise ValueError('checkpoint_coverage_gap')
                    for kind in ('wifi','ble'):
                        if elapsed - last_media.get(kind,0) > 45:
                            raise ValueError('media_coverage_gap_'+kind)
            raw.flush(); os.fsync(raw.fileno())
        if acquisition is not None and not acquisition.acquired:
            result['errors'].append('no_valid_checkpoint_during_observation')
        for kind in ('wifi','ble'):
            if (a.reset or continuity) and (kind not in last_media or a.seconds-last_media[kind]>45): result['errors'].append('late '+kind+' missing')
    except BaseException as e:
        result['errors'].append(type(e).__name__+': '+str(e))
    finally:
        if port is not None:
            try: port.close()
            except Exception as e:
                result['errors'].append('port_close: '+type(e).__name__)
                result['port_release_confirmed'] = False
        try: lease.close()
        except Exception as e: result['errors'].append('lease_close: '+type(e).__name__)
        result.update(state='terminal', elapsed_seconds=time.monotonic()-started,
                      raw_bytes=total, raw_sha256=digest.hexdigest(),
                      acquisition_input_bytes=acquisition_input_bytes, verifier_input_bytes=verifier_input_bytes,
                      raw_bytes_not_submitted_to_acquisition=total-acquisition_input_bytes, periodic_times=samples,
                      last_media_seconds=last_media)
        if monitor:
            try:
                result['monitor'] = monitor.summary(result['elapsed_seconds'])
                if continuity and not result['monitor']['passed']: result['errors'].append('monitor_failed')
                if a.reset:
                    blocking = set(result['monitor']['failures'])-{'fewer than two valid periodic status samples'}
                    if blocking: result['errors'].append('monitor_failed')
                    if monitor.boots != 1 or not result['startup_identity_seen'] or not monitor.statuses:
                        result['errors'].append('fresh_boot_identity_missing')
                    if not monitor.psram_ready or not monitor.memory_stats or any(x['external_free']<=0 for x in monitor.memory_stats):
                        result['errors'].append('PSRAM_evidence_missing_or_exhausted')
                    if not result['firmware_evidence']: result['errors'].append('firmware_boot_evidence_missing')
            except Exception as e: result['errors'].append('monitor_summary: '+type(e).__name__)
        if acquisition is not None:
            result['checkpoint_acquisition'] = acquisition.summary()
        if verifier:
            try:
                result['integrity'] = verifier.summary()
                result['anchored_blocks_passed'] = bool(verifier.verified_blocks and not (verifier.errors - ({'missing_initial_checkpoint'} if not a.reset else set())))
                result['whole_stream_passed'] = result['integrity']['passed'] and (acquisition is None or acquisition.prefix_bytes == 0)
            except Exception as e: result['errors'].append('verifier_summary: '+type(e).__name__)
        result['bounded_observation_completed'] = not result['errors'] and result['elapsed_seconds'] >= a.seconds
        result['continuity_observation_qualified'] = bool(continuity and result['bounded_observation_completed'] and result.get('anchored_blocks_passed', False))
        result['last_checkpoint_progress_seconds'] = last_block_progress
        result['media_seen'] = {kind: kind in last_media for kind in ('wifi', 'ble')}
        result['passed'] = False  # This bounded comparison never grants endurance/whole-device acceptance.
        receipt(a.output/'result.json', result)
    return 0 if result['bounded_observation_completed'] else 1
if __name__ == '__main__': raise SystemExit(main())
