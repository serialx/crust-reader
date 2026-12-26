# Drawing references for fd624d61d

The [frozen C++](manifest.json) at b25332463 has the same metric definitions
and caption bodies as fd624d61d. The only changes in the four theme headers
are the removal of the progress and text field methods. The SDK at the base
is 91af3399f.

Run `python3 test/ui_settings/test_theme_selection.py` from the repository
root. It compares both writers with [the table](../ui_settings/theme-facts.golden)
generated from fd624d61d. The first five columns give raw values 0 through
4 on a C3. The last two give 4 with PSRAM, before and after hiding hints.
The table uses exact hexadecimal values for the floating point ratios.
The selection tests also change a battery width to check rejection.

The three functions extracted by [clock_methods.py](../text_golden/clock_methods.py)
are BaseTheme and LyraTheme `drawSubHeader` and BaseTheme `drawHelpText`.
The host uses the same Ubuntu test face for all three font IDs. The
[record format](../text_golden/caption_pixels.py) keeps the font ID and the
cut at each call. Pixels are the renderer bytes before panel inversion.
The right label measures during every call, so those cases use direct strip
drawing. Help and absent-right cases also exercise prepared text replay.

Build the `ThemeTextPixels` target under `test/text_golden` and run the
`ThemeCaptionPixels` CTest. A future renderer can emit the same record
stream and use the same comparator. Never update the frozen bytes from
the implementation being checked.
