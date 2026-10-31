"""Summarize exact-path MPQ audio recovery; never search/replace by basename.

Run after region_audio_probe --export-missing-sound (and optional separately
audited patch archive exports). Reads source reports and exported byte snapshots.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--report', action='append', required=True)
    ap.add_argument('--output', default='artifacts/all-content/region-audio-recovery-manifest.json')
    ap.add_argument('--decode', action='store_true', help='Run actual PCM decoding with ffmpeg')
    args = ap.parse_args()
    existing_text = Path('crates/survivors_client/src/assets/content/model/supplemental.rs').read_text(encoding='utf-8')
    existing = {p.lower().replace('/', '\\') for p in re.findall(r'r"([^"]+)"', existing_text)}
    files = {}
    for report_path in args.report:
        report = json.loads(Path(report_path).read_text(encoding='utf-8-sig'))
        for kit in report['kits']:
            for f in kit['files']:
                if f['available']:
                    continue
                key = f['path'].replace('/', '\\').lower()
                row = files.setdefault(key, {
                    'path': f['path'], 'original_available': False,
                    'already_allowlisted': key in existing, 'source_kits': [],
                    'recoveries': [], 'failed_lookups': [],
                })
                binding = {'id': kit['id'], 'name': kit['name'], 'owners': kit['owners']}
                if binding not in row['source_kits']:
                    row['source_kits'].append(binding)
                s = f['supplemental']
                if s['available']:
                    recovery = {**s, 'source_report': report_path}
                    if recovery not in row['recoveries']:
                        row['recoveries'].append(recovery)
                else:
                    failure = {'source_report': report_path, 'error': s.get('error')}
                    if failure not in row['failed_lookups']:
                        row['failed_lookups'].append(failure)

    ffprobe = shutil.which('ffprobe')
    ffmpeg = shutil.which('ffmpeg')
    if args.decode and (not ffprobe or not ffmpeg):
        raise RuntimeError('--decode needs ffprobe and ffmpeg on PATH')

    def inspect(row):
        for recovery in row['recoveries']:
            name = recovery.get('export_path')
            if not name:
                recovery['snapshot_validation'] = 'not exported; archive availability only'
                continue
            path = Path(name)
            raw = path.read_bytes()
            assert len(raw) == recovery['bytes'], (row['path'], 'byte length changed')
            recovery['sha256'] = hashlib.sha256(raw).hexdigest()
            recovery['snapshot_validation'] = 'exact exported byte count and SHA-256'
            if ffprobe:
                result = subprocess.run([ffprobe, '-v', 'error', '-show_format', '-show_streams',
                                         '-of', 'json', str(path)], capture_output=True, text=True,
                                        encoding='utf-8', errors='replace')
                recovery['container_probe'] = {
                    'exit_code': result.returncode,
                    'result': json.loads(result.stdout) if result.stdout.strip() else {},
                    'stderr': result.stderr.strip(),
                }
                recovery['container_valid'] = result.returncode == 0 and not result.stderr.strip()
            if args.decode:
                result = subprocess.run([ffmpeg, '-v', 'error', '-i', str(path), '-vn', '-f',
                                         'null', '-'], capture_output=True, text=True,
                                        encoding='utf-8', errors='replace')
                recovery['pcm_decode'] = {'exit_code': result.returncode, 'stderr': result.stderr.strip()}
                recovery['pcm_valid'] = result.returncode == 0 and not result.stderr.strip()
        return row

    with ThreadPoolExecutor(max_workers=4) as executor:
        rows = list(executor.map(inspect, files.values()))
    rows.sort(key=lambda row: row['path'].lower())
    result = {
        'source_reports': args.report,
        'policy': 'Original DBC identities unchanged; same full path only; explicit source archive and byte hash; no patch-3/4 override or basename substitution',
        'scope': 'Potential region/subzone/WMO audio dependency inventory, not proof of active geometry claim, scheduling, mixing, or heard playback',
        'unique_missing_original_files': len(rows),
        'recoverable_files': sum(bool(row['recoveries']) for row in rows),
        'unrecovered_files': sum(not row['recoveries'] for row in rows),
        'container_valid_files': sum(any(r.get('container_valid') for r in row['recoveries']) for row in rows),
        'pcm_valid_files': sum(any(r.get('pcm_valid') for r in row['recoveries']) for row in rows),
        'files': rows,
    }
    Path(args.output).write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print(json.dumps({k: result[k] for k in ['unique_missing_original_files', 'recoverable_files', 'unrecovered_files', 'container_valid_files', 'pcm_valid_files']}, ensure_ascii=False))


if __name__ == '__main__':
    main()
