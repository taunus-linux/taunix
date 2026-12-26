#!/usr/bin/env python3
"""Fill the speaker-amp tuning slot of TECHO5's athena boot image.

The TAS5805M amp needs Amazon's tuning table, which is not redistributable;
it is read from this unit's own stock Fire OS boot image (from the backup)
using TECHO5's installer functions, checked against their known hashes, and
written into the empty slot of the mainline boot image (header id recomputed).

usage: make-boot.py <techo5 checkout> <boot-athena.img> <stock boot.img> <out.img> [compatible]
"""
import hashlib
import importlib.util
import sys
from pathlib import Path

if len(sys.argv) not in (5, 6):
    sys.exit(__doc__)
techo5, boot_path, stock_path, out_path = sys.argv[1:5]
compatible = sys.argv[5] if len(sys.argv) > 5 else 'amzn,athena-pvt'

spec = importlib.util.spec_from_file_location('install_athena', f'{techo5}/tools/install-athena.py')
ia = importlib.util.module_from_spec(spec)
sys.path.insert(0, f'{techo5}/tools')
spec.loader.exec_module(ia)

boot = Path(boot_path).read_bytes()
stock = Path(stock_path).read_bytes()
ia.check_techo5_boot(boot, boot_path)
table, letter, desc, cfg, source = ia.stock_amp_tuning(stock, compatible)
print(f'speaker-config {cfg} ({source}): table {letter}, {desc}')
filled = ia.fill_slot(boot, table)
if ia.read_slot(filled) != table:
    sys.exit(f'{boot_path}: the filled slot does not read back as the tuning table')
Path(out_path).write_bytes(filled)
print(f'amp tuning: {len(table)} bytes, sha256 {hashlib.sha256(table).hexdigest()}')
print(f'{out_path}: sha256 {hashlib.sha256(filled).hexdigest()}')
