"""Rebuild original local traffic models and fixture pivots."""

import argparse
import subprocess
from pathlib import Path

from dimensions import MODELS
from geometry import OUT
from saloon import Shell

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        '--detail',
        action='store_true',
        help='Build and compress close-up variants (requires bun install in app)',
    )
    parser.add_argument('names', nargs='*', metavar='MODEL')
    args = parser.parse_args()
    for name in args.names or MODELS:
        if name == 'HigerA10':
            from bus import build

            build(detail=args.detail)
        else:
            Shell(name, detail=args.detail).build()
    if args.detail:
        subprocess.run(
            [
                'bun',
                Path(__file__).resolve().parents[1] / 'compress_models.mjs',
                '--round-mesh',
                *[OUT / 'detail' / (name + '.glb') for name in args.names or MODELS],
            ],
            check=True,
        )
