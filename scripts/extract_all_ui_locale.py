"""Read the complete original zh-CN catalog after the exact executable SHA check."""
import argparse
import json
from pathlib import Path
from extract_original_equipment import PE

ROOT = Path(__file__).resolve().parents[1]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=ROOT.parent / 'azeroth-client-reference/AzerothSurvivors.exe')
    parser.add_argument('--output', type=Path, default=ROOT / 'crates/survivors_client/src/survivors_ui/all-content-zh-CN.json')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    source = PE(args.exe)
    catalog = source.catalogs()['zh-CN']
    data = (json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True) + '\n').encode('utf8')
    if args.check:
        if args.output.read_bytes() != data:
            raise SystemExit('Original UI catalog differs; regenerate from the pinned source.')
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(data)
    print(json.dumps({'entries': len(catalog), 'source_sha256': source.sha, 'read_only_source': True}))

if __name__ == '__main__':
    main()
