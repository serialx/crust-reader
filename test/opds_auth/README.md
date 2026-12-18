# OPDS authentication parity

Run `RUSTC_BOOTSTRAP=1 python3 test/opds_auth/compare.py` from the checkout
with the pinned SDK, Rust toolchain, C++17 and Expat. Use `--baseline` to
exercise only the SDK. All inputs are synthetic. Keep the intermediate
binary traces in the pipes between processes. They contain form bodies
and callback values.

The SDK client uses an injected OpdsTransport for catalog challenges.
The separate implicit flow constructs SecureHttpClient directly. The fake
keeps its real URL parsing and resolution and records each accepted URL,
ordered user agent and added headers, method and body before supplying a
scripted response. Transport-generated HTTP framing is outside this test.
The comparison includes each field and return flag, even on malformed
documents, and the terminal success flag and token bytes.

Each output pair gives peak live heap bytes requested by the SDK and Rust
respectively. Both measurements exclude input fixtures, recording space,
stack storage, allocator overhead and network buffers. Both include page
capture for implicit login. The Rust driver uses exact capacity for the
retained prefix and counts old and new allocations together during growth.
It fails each allocation in turn, verifies cleanup and repeats the case.
