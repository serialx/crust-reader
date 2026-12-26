"""Run once in a scratch checkout: sleep marks, and forced crash and message screens. Test image only."""
from pathlib import Path
import subprocess,sys
subprocess.run([sys.executable,Path(__file__).parent/'B/E/instrument.py','candidate'],check=True)
p=Path('src/main.cpp'); s=p.read_text(); needle='  } else if (rebootedFromPanic) {'
assert s.count(needle)==1
p.write_text(s.replace(needle,'''  } else if (Storage.exists("/.crosspoint/integ38-message.json")) {
    activityManager.goToFullScreenMessage("SD card error", EpdFontFamily::BOLD);
  } else if (Storage.exists("/.crosspoint/integ38-crash.json")) {
    activityManager.goToCrashReport();
'''+needle))
