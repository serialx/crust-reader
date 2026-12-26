# Network owner transcripts

From the repository root, use the ordinary host build directory and its
xp-ffi host archive. The default CTest case runs the comparison. The second
command also compiles five changes in a temporary copy of the live paths.

```sh
host=build/test
cmake --build "$host" --target xp_ffi_host_build -j4
ctest --test-dir "$host" -R '^net_native_freeze$' --output-on-failure
python3 test/web_server/net_freeze/run.py --archive "$host"/xp-ffi-host-target/*/release/libxp_ffi.a --faults
```

Each line records one uninterrupted case. `native.golden` holds the C and N
observations from NETD `e292d1241`. The I expectations expand from the
complete input matrix in `expected_input()`. Keep these expectations when
connecting a replacement owner. Change the live adapter and the fault
injection sites together.

* **C** compiles the live Rust request owner and parser with the host
  archive's core library. The adapter traces typed calls to the native
  functions and scripted services. The owner creates and destroys the
  context around each RPC. The harness also exercises replacement directly.
  `request=slot/size` comes from the caller. Allocation and release use
  `slot/size#ordinal`, where zero means refusal. `clear` lists the two
  vector lengths, password length and encoded length before reset. A normal
  clear visits slots in ascending order. On an execution error the 503
  precedes destruction in reverse slot order. The service doubles perform
  no cryptography. Replies are checked in memory and recorded by status,
  length and outcome only. Never print request or reply contents.
* **N** records the picker setup calls, both status branches and all 16 bytes
  of each address destination. Both the web path and the picker use the
  live Rust decimal writer and the single native address sample. Bytes beyond the terminator retain the
  initial fill. The station and AP supply different addresses on every pass.
* **I** samples held Back, pressed Back and the Home gesture for every
  action and bit combination with both empty and prefilled button masks.
  The production button owner reads the frame through scripted probes and
  the native gesture leaf. The other input fields must survive unchanged.
