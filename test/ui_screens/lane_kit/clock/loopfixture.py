"""Run once in a scratch checkout: loopback plugin hub, NTP server and a fixed clock. Test image only."""
import subprocess,sys,shutil
from pathlib import Path
d=Path(__file__).parent
assert sys.argv[1:]==['--patch']
saved={}
def edit(path,a,b):
 p=Path(path)
 src=p.read_text()
 saved.setdefault(p,src)
 assert a in src,a
 p.write_text(src.replace(a,b))
if True:
 edit("rust/crates/xp-ffi/src/app/catalog/hub.rs","https://pluginhub.crosspointreader.com/","http://10.0.2.2:18736/hhhhhhhhhhhhhhhh/")
 hal="lib/hal/HalClock.cpp"
 ui="test/ui_screens/firmware/UiOracleEntry.cpp"
 legacy="src/activities/settings/ClockSyncActivity.cpp"
 native="src/activities/reader/RustEpubResources.cpp"
 edit(ui,"void uiOracleEnter(",'''#include <HalClock.h>
char fixtureMode;
bool sc2Connected() {
  static int calls;
  if (fixtureMode == 'd') return ++calls == 1;
  return fixtureMode == 's' || fixtureMode == 'f';
}
void uiOracleEnter(''')
 edit(ui,"  const auto selected = uiOracleCase",'''  if (size == 4 && !memcmp(selector,"sc2",3)) {
    fixtureMode = selector[3];
    XpHalClockServices services;
    halClock.readContext(services)->available = true;
    return;
  }
  const auto selected = uiOracleCase''')
 edit(hal,'HalClock halClock;', 'extern char fixtureMode;\nHalClock halClock;')
 edit(hal,'if (!clock._sdkRtc.now(dt)) return false;', '''if (fixtureMode) {
                  *date = {2026,1,1,9,0,17};
                  clock.lastReadMs = millis();
                  return true;
                }
                if (!clock._sdkRtc.now(dt)) return false;''')
 edit(hal,'extern char fixtureMode;',"""extern char fixtureMode;
#include <WiFiUdp.h>
static WiFiUDP testUdp;
static unsigned long testTime;
static void sendTimeRequest() {
  uint8_t request[48]{};
  request[0] = 0x23;
  testUdp.begin(20543);
  testUdp.beginPacket(IPAddress(10,0,2,2), 18123);
  testUdp.write(request, sizeof(request));
  testUdp.endPacket();
  delay(1200);
}
static bool receivedTime() {
  if (testUdp.parsePacket() != 48) return false;
  uint8_t packet[48];
  if (testUdp.read(packet,48) != 48 || packet[0] != 0x24) return false;
  uint32_t seconds;
  memcpy(&seconds, packet+40, sizeof(seconds));
  testTime = ntohl(seconds) - 2208988800U;
  return true;
}""")
 edit(hal,'c.clock->setTimezone(c.timezone);','testUdp.stop(); c.clock->setTimezone(c.timezone);')
 edit(hal,'configTzTime("UTC0", "pool.ntp.org", "time.nist.gov");','sendTimeRequest();')
 edit(hal,"sntp_get_sync_status() == SNTP_SYNC_STATUS_COMPLETED","receivedTime()")
 edit(hal,"const time_t now = time(nullptr);","const time_t now = testTime;")
 edit(hal,'return c.clock->_sdkRtc.set(dt);','return true;')
