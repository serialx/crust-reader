"""Build private transport and crypto leaves without linking the activity or HTTP server."""

import sys
from pathlib import Path

src = Path(__file__).resolve().parents[2] / "src"
clip = (src.parent / "test/notes/legacy/ClippingSync.cpp").read_text()
web = (src.parent / "test/web_wire/legacy/src/network/CrossPointWebServer.cpp").read_text()


def between(text, start, end):
    if text.count(start) != 1:
        raise ValueError(f"Review fixture boundary {start!r}")
    i = text.index(start)
    return text[i : text.index(end, i)]


Path(sys.argv[3]).write_text(between(clip, "constexpr size_t BUFFER_SIZE", "}  // namespace"))
Path(sys.argv[1]).write_text(
    "static auto pluginHash = "
    + between(web, "[](void*, XpWebText plugin, uint8_t* hash)", ",\n    .serial")
    + ";\nstatic auto webCrypto = "
    + between(web, "[](void* ctx, uint32_t operation, XpWebText a,", ",\n    .output")
    + ";\n"
)

fetch = web[web.index("struct WebFetchBridge :") :]
Path(sys.argv[2]).write_text(
    between(fetch, "  template <typename Configure>", "  static WebFetchBridge& fetch")
    + "  inline static constexpr auto run = "
    + between(fetch, "[](void* ctx, size_t offset, const char* method", ",\n    .configure")
    + ";\n  inline static constexpr auto configure = "
    + between(fetch, "[](void*, void* client, const char* agent", ",\n    .time")
    + ";\n"
)
