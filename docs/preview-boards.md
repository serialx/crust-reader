# Owner checks for the preview readers

These checks describe expected results for the [esp-hal build](esp-hal.md).
There is no model of either chip in the reader emulator. A host comparison
cannot measure rail timing, current, touch accuracy or the picture on glass.
The preview and the published application share the same version text.
Record the board revision and controller, the profile, the SHA-256 of
each application and the first step whose result differs.

Use the same card, charged battery, settings, orientation and two-page
test book for the published build and for the matching preview application.
Keep a backup and use a spare card for transfers. Use the owner's usual
application update procedure. Keep the installed loader, partition table,
recovery image and settings area. On Picco keep the factory recovery slot.
Where a check uses the USB drive, close files and eject it on the computer
before disconnecting. Check the copy again in Files after the reader restarts.
The clock check uses a board that already has a valid time.

## Seeed Sticky

built and compared on the Mac, never run

Profile `sticky`. Built-in keys and touch share navigation.

1. Start on battery. Home appears with the same language and theme.
2. Open Files. The book and its folder appear on the shared SPI card.
3. Move with Up and Down. Each short press moves one row.
4. Tap the shared key. It confirms the selected item once.
5. Tap a screen control and lift off. The GT911 selects only that control.
6. Open the book and turn both ways. Text stays legible after the full and fast redraws.
7. Check the clock and battery. Time advances and the gauge reports a plausible level.
8. Connect USB. A serial port appears and the reader keeps the card mounted.
9. Disconnect and hold the shared key for sleep. The sleep picture remains and touch cannot wake it.
10. Wake with the same key. The last page opens and the card is readable.

## Waveshare ESP32-S3-ePaper-3.97

built and compared on the Mac, never run

Profile `ws397`. Use the GPIO0 key for Back and wake.

1. Start the reader. The power controller brings up the display and Home appears.
2. Open Files with OK. The four-line card lists the test book.
3. Press Up, Down and OK in turn. The highlight moves and the selected item opens.
4. Press Back once. The previous view returns without a second action.
5. Turn a page and request a full redraw. Both pictures match the reference.
6. Check time and the battery icon. The clock advances and the power controller reports charge.
7. Enable tilt navigation and tilt twice in opposite directions. Each gesture gives the reference action.
8. Start USB transfer. The computer lists `CrossPoint_WS397` and can copy a small file.
9. Eject and reopen Files. The copied file is present and opens correctly.
10. Sleep and wake with GPIO0. The panel restarts and redraws the saved page.

## Xteink X4 Pro

built and compared on the Mac, never run

Profile `x4pro`. Record the detected controller and panel revision.

1. Boot on battery. Home appears in the saved orientation.
2. Open Files from touch. The one-line card lists the test book.
3. Open the book and use the two side keys. Each key turns one page in its assigned direction.
4. Tap the Home control. Home appears with the correct last-read entry.
5. Change brightness, then warmth. Output changes smoothly and both channels turn off at zero.
6. Compare a full redraw and several quick turns. Text and margins match on this panel.
7. Check the clock and battery before and after connecting USB. The clock advances and charging is indicated when active.
8. Start USB transfer. The computer lists `CrossPoint_X4_Pro` and a file copy completes.
9. Eject and reopen the file. Its contents match the original.
10. Unplug, sleep and wake with Power. The last page returns with touch and light settings intact.

## Xteink X4 Classic

built and compared on the Mac, never run

Profile `x4c`. Keep any saved panel choice for both runs.

1. Start the reader. Home draws with the same panel orientation and contrast.
2. Open Files. The one-line card lists folders and books.
3. Exercise all six navigation keys. Each follows its configured action exactly once.
4. Open the book. The page fills the expected area without mirroring.
5. Turn quickly and request a full redraw. The previous page clears as on the reference.
6. Enable tilt and rotate in both directions. The motion sensor gives the configured action.
7. Check clock and battery. Time advances and charge changes are reported.
8. Start USB transfer. The computer lists `CrossPoint_X4_Classic` and accepts a test file.
9. Eject and open the copy. The reader returns to local card access and the contents match.
10. Sleep and wake with Power. The selected panel and saved page remain correct.

## MetalIO EInk4

built and compared on the Mac, never run

Profile `metalio_eink4`. Check the side keys and haptic response separately.

1. Start on battery. Home and the saved settings appear.
2. Open Files. The one-line card shows the book.
3. Press each volume key and Confirm. The configured navigation actions happen once each.
4. Select a control by touch. The intended item opens and lifting off stops input.
5. Enable haptics and trigger a control. The motor pulses and stops.
6. Enable tilt and turn the reader. The configured action occurs in the correct direction.
7. Read the clock and battery, then turn a page. Both readings and the redraw match the reference.
8. Start USB transfer. The computer lists `CrossPoint_Metalio_EInk4` and accepts a copy.
9. Eject and check Files. The copy opens and local reading resumes.
10. Request shutdown and restart with Power. The display retains the sleep picture, the motor stays off and the last page returns.

## M5Stack Paper Mono

built and compared on the Mac, never run

Profile `papermono`. The power button belongs to the M5PM1.

1. Start with the PMIC button. Home appears without repeated resets.
2. Open Files. The four-line card lists the book.
3. Use each physical navigation key. The highlight moves in the assigned direction.
4. Tap and release a control. Touch selects it once.
5. Turn the light up, then off. Brightness follows the control and the light goes dark.
6. Compare a full redraw and a fast page turn. Text and margins remain correctly oriented.
7. Check the clock, battery and tilt controls. The clock advances, charge is plausible and tilt follows the setting.
8. Start USB transfer. The computer lists `CrossPoint_Paper_Mono` and accepts a file.
9. Eject and open the copy. Its contents match and the card remains accessible.
10. Request shutdown, then click Power. The PMIC cuts power and a cold start restores the saved page.

## EEGO Reader A4

built and compared on the Mac, never run

Profile `eego_a4`. Check the light only on a model fitted with one.

1. Start with Power. The latch keeps the reader on after release.
2. Open Files and a book. The separate card bus stays readable during display activity.
3. Press Up and Down. The view moves once per press in the configured direction.
4. Tap near each corner and lift. Controls respond at their displayed positions.
5. Check the light setting. A fitted light changes brightness and warmth. Unlit boards keep the reference controls.
6. On the calibration screen, confirm once and leave power connected. The progress message ends and a full redraw restores the picture.
7. Reopen the book and check the clock and battery. Text is stable and both readings are plausible.
8. Start USB transfer. The computer lists `CrossPoint_EEGO_A4` and accepts a small file.
9. Eject and check the copy. The reader can open it from Files.
10. Disconnect, sleep and wake with Power. The saved page returns with the calibrated contrast.

## Onyx Picco or BOOX Tiles

built and compared on the Mac, never run

Profile `picco`. Use the installed application slot and keep factory recovery intact.

1. Start on battery. The same panel variant draws Home with the expected orientation.
2. Open Files. The four-line card lists the test book.
3. Press Up and Down, then move the slide switch. The configured key and switch actions match the reference.
4. Tap a control and lift off. Touch selects it once and releases.
5. Adjust brightness and warmth. Both light channels respond and switch off at zero.
6. Open the book and turn with tilt enabled. Motion and the fast redraw match the reference.
7. Connect USB and check time and charge. The clock advances and the charger state follows the cable.
8. Start USB transfer. The computer lists `CrossPoint_Picco` and accepts a small file.
9. Eject, verify the copy and disconnect. Files reopens the copy and the card stays usable.
10. Sleep on battery and wake with Power. The saved page returns without entering recovery.

## OnePage Reader

built and compared on the Mac, never run

Profile `onepage`. The panel reset and card power share a pin.

1. Start on battery. Home draws in the saved language and orientation.
2. Open Files. The shared SPI card lists the test book.
3. Press the four front keys separately. Each resistor-ladder position produces one assigned action.
4. Test the side keys. The two navigation keys and Power follow their configured functions.
5. Open the book and request a full redraw. The display clears and the next card read succeeds.
6. Turn forward and back quickly. The text and page number match the reference.
7. Read the battery indicator. Its level is plausible and remains stable across redraws.
8. Connect USB. Serial appears, the charging indication follows the cable and local reading continues.
9. Disconnect and sleep. The sleep picture remains while the shared rail is off.
10. Wake with Power. The previous page opens and the card is readable again.
