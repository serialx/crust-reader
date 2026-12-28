# X3 shipping probes

On macOS run `python3 rust/crates/crust-sim/run.py`. The optional argument is the
build directory. The program runs each probe twice, checks ordered calls and
expected stops, then prints one transcript. No Home frame is drawn. The
single-thread driver drains one notification after a loop. It cannot model the
14 loop entries during the first Home transfer in the X3 capture.

The subprocess builds the same xp-ffi archive as X3 release with its firmware
cfg and log level. The C++ entry uses the firmware headers, native pointer width,
and public cold-start inputs. No hardware, card or radio is touched. The Rust
runner and the ordinary host tests never receive the shipping cfg.

The TSVs are the compact intervals of join58 e32a2d6f9, ui_oracle,
x3-o0-d0-boot, from the Rust-object boundary trace. Columns give edge number,
owner (Rust, first service, input or drawing kit), and call. Addresses shared
with xp_library_hash and xp_display_abi_version use their setup names.
Callback names identify the fields instead of the linker's C++ lambda ordinals.
The Boot probe starts with xp_app_init, skips setup and font discovery, then
compares navigation through the first viewport query. The startup log hook is
visible even at release level, where the device suppresses debug text.

The trial link enumerates missing functions and data. A second link supplies
fatal tail calls and inaccessible data pages. Unsupported table slots get
typed fatal callbacks generated from the preprocessed headers. See missing.txt
in the build directory. Exit 86 means a named stop. Any other exit or unexpected
name fails the runner. This native archive edge ends with the pilot.
