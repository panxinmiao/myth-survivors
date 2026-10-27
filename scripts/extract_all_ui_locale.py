"""Read both original locale catalogs after the exact executable SHA check."""
import argparse
import json
from pathlib import Path
from extract_original_equipment import PE

ROOT = Path(__file__).resolve().parents[1]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, default=ROOT.parent / 'azeroth-client-reference/AzerothSurvivors.exe')
    parser.add_argument('--locale', choices=['all', 'zh-CN', 'en-US'], default='all')
    parser.add_argument('--output', type=Path, help='Single-locale output; requires --locale zh-CN or en-US')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.output and args.locale == 'all':
        parser.error('--output requires one explicit --locale')
    source = PE(args.exe)
    catalogs = source.catalogs()
    rows = []
    for locale in (['zh-CN', 'en-US'] if args.locale == 'all' else [args.locale]):
        catalog = catalogs['en' if locale == 'en-US' else locale]
        target = args.output or ROOT / f'crates/survivors_i18n/locales/source-{locale}.json'
        data = (json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True) + '\n').encode('utf8')
        if args.check:
            if target.read_bytes() != data:
                raise SystemExit(f'Original {locale} catalog differs; regenerate from the pinned source.')
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
        rows.append({'locale': locale, 'entries': len(catalog), 'output': str(target)})
    print(json.dumps({'catalogs': rows, 'source_sha256': source.sha, 'read_only_source': True}))

if __name__ == '__main__':
    main()
