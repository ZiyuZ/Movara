"""Rebuild original local traffic models and fixture pivots."""

import argparse

from dimensions import MODELS
from saloon import Shell

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('names', nargs='*', metavar='MODEL')
    args = parser.parse_args()
    for name in args.names or MODELS:
        if name == 'HigerA10':
            from bus import build

            build()
        else:
            Shell(name).build()
