"""Link the retired C++ catalog helpers only into their native oracles."""
from pathlib import Path


def helpers(build):
    frozen = Path(__file__).parent / "legacy/src/util"
    source = (frozen / "PluginHttp.cpp").read_text()
    intro = source[:source.index("// Resolves the caller")]
    text = (intro.replace('#include "PluginHttp.h"', f'#include "{frozen}/PluginHttp.h"')
            + "} // namespace\nnamespace pluginhttp {\n"
            + source[source.index("Value resolvePath"):source.index("std::string escapeUrl(")]
            + source[source.index("std::string inPluginDir"):source.index("namespace {\nstruct ResponseSink")]
            + "} // namespace pluginhttp\n")
    output = build / "http_helpers.cpp"
    output.write_text(text)
    return output
