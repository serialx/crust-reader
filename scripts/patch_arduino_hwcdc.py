"""Build Arduino 3.3.11's HWCDC.cpp so that a lost transmit interrupt cannot silence USB serial.

The driver sends only from the latched IN_EMPTY event. The host can collect the
last packet between the interrupt's FIFO check and its clear, which erases the
new event. The FIFO is then empty and no further event comes. A flush of the
empty FIFO sends a zero-length packet, and its collection is a new event.
"""

import json
from pathlib import Path


# The producer's wakeup: a free FIFO without a latched event cannot raise one.
ENABLE_BEFORE = """  portENTER_CRITICAL_SAFE(&hw_cdc_tx_mux);
  usb_serial_jtag_ll_ena_intr_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
  portEXIT_CRITICAL_SAFE(&hw_cdc_tx_mux);
"""

ENABLE_AFTER = """  portENTER_CRITICAL_SAFE(&hw_cdc_tx_mux);
  usb_serial_jtag_ll_ena_intr_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
  // Free FIFO but no latched event: the wakeup was lost. An empty packet makes a new one.
  if (usb_serial_jtag_ll_txfifo_writable() == 1 && !(usb_serial_jtag_ll_get_intraw_mask() & USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY)) {
    usb_serial_jtag_ll_txfifo_flush();
  }
  portEXIT_CRITICAL_SAFE(&hw_cdc_tx_mux);
"""

CLEAR_BEFORE = """    } else {
      usb_serial_jtag_ll_clr_intsts_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
    }
"""

CLEAR_AFTER = """    } else {
      usb_serial_jtag_ll_clr_intsts_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
      // The host may have taken the packet after the FIFO check, and the clear erased that event.
      if (tx_ring_buf != NULL && usb_serial_jtag_ll_txfifo_writable() == 1) {
        usb_serial_jtag_ll_txfifo_flush();
      }
    }
"""


def patch_source(source, version):
    if version != "3.3.11" or source.count(ENABLE_BEFORE) != 1 or source.count(CLEAR_BEFORE) != 1:
        raise RuntimeError("Review the Arduino HWCDC transmit patch for this framework version")
    return source.replace(ENABLE_BEFORE, ENABLE_AFTER).replace(CLEAR_BEFORE, CLEAR_AFTER)


def patch_hwcdc(env, node):
    framework = Path(env.PioPlatform().get_package_dir("framework-arduinoespressif32"))
    upstream = framework / "cores/esp32/HWCDC.cpp"
    if Path(node.srcnode().get_abspath()).resolve() != upstream.resolve():
        return node
    version = json.loads((framework / "package.json").read_text())["version"]
    patched = patch_source(upstream.read_text(encoding="utf-8"), version)
    target = Path(env.subst("$BUILD_DIR")) / "patched/HWCDC.cpp"
    if not target.is_file() or target.read_text(encoding="utf-8") != patched:
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(patched, encoding="utf-8")
    return env.File(str(target))


Import("env")
env.AddBuildMiddleware(patch_hwcdc, "*HWCDC.cpp")
