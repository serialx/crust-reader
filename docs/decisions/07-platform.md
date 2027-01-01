# 7. The chip platform is esp-hal with Embassy

2027-01-01

The firmware moves from Arduino and the ESP-IDF SDK to a Rust program on
esp-hal and the Embassy libraries, with async tasks and drivers in the
idiomatic Embassy form. Speed, memory and size may get worse during the
move. They are repaired in one pass at its end, not step by step. Decided
with it: Bluetooth page turners are paired again after the switch. The
idle state is the processor's wait for interrupt, without a 10 MHz clock
step; the maintainer judges battery drain on a daily device. The C3 has no
low-voltage protection until esp-hal offers one; this is a documented
difference. Watchdogs, crash reports and update rollback follow esp-hal
and need not match CrossPoint. USB drive mode uses esp-hal's unstable
functions. Saved settings stay byte-compatible, so that people can switch
firmware in both directions.

**Replaces** the last open point of [record 2](02-boundary.md): "The last
decision will be the chip platform". On esp-hal there is no Arduino and no
ESP-IDF runtime. It follows that startup, tasks, the stores and the sleep
sequence are Rust code on the new platform.

**Unchanged.** [Record 1](01-objective.md): the same firmware for the
user, as a Rust library on one platform layer. Files, stored values, cache
versions and protocol identifiers do not change. The drawing kit and the
themes stay C++. A port of more C++ is a separate decision.

**Enforcement.** The coordinator's task cards for the move. The Arduino
firmware stays byte-identical until a complete esp-hal image passes the
full matrix on all boards, the release checks and the device checks.
