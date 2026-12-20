# Host differential fixture

The native server, DAV and activity sources are frozen at fcf2b6064. They
are inputs to the host extractors only. The device uses xp-core web_wire
and the handlers in xp-ffi web/server.

transport.zip contains source only. It includes the server files from
links2004/WebSockets 2.7.3, their license, and the Arduino WebServer.cpp
and Parsing.cpp used on 9e11effd7. Parsing.cpp includes the parent upload
fix, with the firmware link alias omitted. The unmodified parser had
SHA-256 522a46a1b8bed19b5482b65eb96bb87fe068c937c4516d17111179b2e8b88adc.
The archive SHA-256 is fe330007ccb94141978e5be8951103f8e8d4f303c5ac9369c94d96d1524aa127.
