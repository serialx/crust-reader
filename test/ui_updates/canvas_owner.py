"""Compile the same update banks and label logic into each canvas probe."""

from pathlib import Path

UPDATES = Path(__file__).resolve().parents[2] / 'rust/crates/xp-ffi/src/app/updates'


def owner():
    manifest = (UPDATES / 'manifest.rs').read_text()
    records = manifest[manifest.index('#[derive(Default, Copy, Clone)]') : manifest.index('#[derive(Default)]')]
    modules = ''.join(
        f'#[path="{UPDATES / name}.rs"] mod {name};\n' for name in ('bank', 'buffers', 'content', 'catalogue')
    )
    return (
        """#![feature(allocator_api)]
#![allow(dead_code)]
use std::{ffi::{c_char, CStr}, mem, ptr};
use catalogue::Catalogue;
use content::Content;
use xp_ui::updates::state::*;
"""
        + modules
        + 'mod manifest {\n'
        + records
        + '}\n'
    )
