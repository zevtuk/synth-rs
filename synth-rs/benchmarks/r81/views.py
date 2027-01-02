"""Time the R81 checkpoints using the unchanged R79 view definitions."""
from argparse import ArgumentParser
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

from build import TOPS
from measure import CORNERS, MODES, STAGES, measure


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--stages", nargs="+", choices=STAGES, default=STAGES)
    parser.add_argument("--tops", nargs="+", choices=TOPS, default=TOPS)
    args = parser.parse_args()
    root = args.root.resolve()
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(lambda row: measure(root, *row), product(args.tops, args.stages, CORNERS, MODES)))
