"""Check the linked simple-screen band entry points and capture their callers' instructions."""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess

p = argparse.ArgumentParser()
p.add_argument('--tool-prefix', required=True)
p.add_argument('release', type=Path)
p.add_argument('comparison', type=Path)
a = p.parse_args()
startup = 'xp_ffi::app::startup::present'
enter = '<xp_ffi::app::startup::Startup>::enter'
crash = '<xp_ffi::app::startup::Startup>::render'
owners = ('xp_native_simple_next_band', 'xp_ffi::app::scene::simple::try_paint')
capture = ('SimpleScreenPresentation::nextComparisonBand()', 'xp_native_simple_next_band',
           'SimpleScreenPresentation::beginComparison()', 'PreparedScreenText::beginPreparation()',
           'PreparedTextLines::emit(', 'PreparedUiLabel::draw(', 'PreparedScreenText::widgetMetric(',
           'GfxRenderer::glyphBaseline(', 'GfxRenderer::drawPositionedGlyphRun(',
           'xp_native_simple_screen', 'xp_native_simple_chrome', 'xp_native_simple_release', owners[1])
# These painters are also used by the production X3 Home and list band source.
shared_paint = ('PreparedScreenText::beginPreparation()', 'PreparedTextLines::emit(', 'PreparedUiLabel::draw(',
                'PreparedScreenText::widgetMetric(', 'GfxRenderer::glyphBaseline(', 'GfxRenderer::drawPositionedGlyphRun(')
release_owners = ('<xp_ffi::app::settings::painted::Frame>::prepare', 'xp_ffi::app::scene::paint')
section = '<xp_ffi::app::settings::section::Editor as xp_ffi::app::Session>::render'
render_section = '<xp_ffi::app::settings::section::Editor>::render_section'
build_section = '<xp_ffi::app::settings::section::Editor>::build'
required = {
    section: render_section,
    render_section: build_section,
    build_section: '<xp_ffi::app::settings::painted::Frame>::prepare',
    enter: startup,
    crash: startup,
    owners[0]: 'SimpleScreenPresentation::nextComparisonBand()',
    owners[1]: 'xp_native_simple_next_band',
    release_owners[0]: 'xp_native_simple_band_prepare',
    release_owners[1]: 'xp_ui::ffi::render',
}
for image, enabled in [(a.release,False),(a.comparison,True)]:
    symbols = subprocess.check_output([a.tool_prefix+'nm','-nSC',image],text=True)
    found = {}
    for line in symbols.splitlines():
        m = re.fullmatch(r'([0-9a-f]+) ([0-9a-f]+) [TtWw] (.+)',line)
        if m: found[m[3]] = (int(m[1],16),int(m[2],16))
    print(image, hashlib.sha256(image.read_bytes()).hexdigest(), 'comparison', enabled)
    for prefix in ('SimpleScreenPresentation::paintBuffered()', 'SettingsUiActivity::', 'SettingsActivity::render(',
                   'BootActivity::', 'CrashActivity::', 'BandedCrashActivity::', 'GfxRenderer::compareUiBands('):
        if any(n.startswith(prefix) for n in found):
            raise ValueError(f"{image}: retired native path {prefix}")
    required[startup] = owners[1] if enabled else 'xp_native_simple_band_prepare'
    for prefix in capture:
        names = [n for n in found if n.startswith(prefix)]
        if bool(names) != (enabled or prefix in shared_paint and 'xp_native_home_band_prepare' in found):
            raise ValueError((image, prefix, names))
        print(prefix, len(names))
    paths = (section, render_section, build_section, enter, crash, startup)
    for name in (owners if enabled else release_owners) + paths:
        start, size = found[name]
        body = subprocess.check_output([a.tool_prefix+'objdump','-dC','--start-address='+hex(start),'--stop-address='+hex(start+size),image],text=True)
        if required[name] not in body:
            raise ValueError(f"{name}: missing linked call to {required[name]}")
        if name == owners[0] and 'SimpleScreenPresentation::beginComparison()' not in body:
            raise ValueError(f"{name}: missing linked call to beginComparison")
        print(body)
