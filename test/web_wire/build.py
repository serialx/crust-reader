"""Build the pinned, local transport sources against scripted TCP and storage."""

from pathlib import Path
from zipfile import ZipFile
import hashlib
import re
import subprocess as sp

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
STUBS = HERE.parent / "web_jobs/stubs"
WEB = HERE / "legacy/src/network"
SERVER = (WEB / "CrossPointWebServer.cpp").read_text()
ROUTES = re.findall(
    r'\{"(.*?)", HTTP_(\w+), .*?(?:s\.(\w+)\(|WebFileBridge::page\(s, (\w+)\))', SERVER
)
assert len(ROUTES) == 42


def target(handler, page):
    return (
        handler.removeprefix("handle")
        if handler
        else "Page" + page.removeprefix("XP_WEB_PAGE_").title().replace("_", "")
    )


def function(src, signature):
    start = src.index(signature)
    return src[start : src.index("\n}", start) + 2] + "\n"


def build(out, packages, archive):
    out.mkdir(parents=True, exist_ok=True)
    ws = out / "transport/src"
    archive_path = HERE / "legacy/transport.zip"
    assert (
        hashlib.sha256(archive_path.read_bytes()).hexdigest()
        == "fe330007ccb94141978e5be8951103f8e8d4f303c5ac9369c94d96d1524aa127"
    )
    with ZipFile(archive_path) as fixture:
        fixture.extractall(out / "transport")
    web = out / "transport/http"
    flags = ["c++", "-std=c++20", "-O1", "-I" + str(out), "-I" + str(HERE)]
    stub = (HERE.parent / "web_server/stubs/WString.h").read_text()
    (out / "WString.h").write_text(
        stub.replace(
            " private:",
            """
  bool concat(char c){return concat(&c,1);}
  bool concat(unsigned char c){return concat(String(c));}
  bool concat(const String& s){return concat(s.data(),s.size());}
  char charAt(size_t i)const{return i<size()?at(i):0;}
  void remove(size_t a,size_t n){erase(a,n);}
  bool equalsIgnoreCase(const String& s)const{return !strcasecmp(c_str(),s.c_str());}
  void replace(const char* from,const char*){std::erase(static_cast<std::string&>(*this),*from);}
 private:""",
        )
    )
    for h in ("WiFi.h", "WiFiClientSecure.h", "IPAddress.h", "esp_system.h"):
        (out / h).write_text("")
    (out / "Arduino.h").write_text("""#pragma once
#include "Socket.h"
#define ESP_ARDUINO_VERSION_VAL(a,b,c) (a)
#define ESP_ARDUINO_VERSION 3
#ifdef ESP32
#define LOG_INF(...)
#endif
#define bit(n) (1u<<(n))
#define READ_PERI_REG(x) 1
#define F(s) s
using WiFiClient=NetworkClient;
using WiFiClientSecure=NetworkClient;
using WiFiServer=Listener;
inline long random(long){return 0;}
inline void randomSeed(unsigned long){}
inline struct {size_t getFreeHeap(){return 200000;}} ESP;
""")
    (out / "hwcrypto").mkdir(exist_ok=True)
    (out / "hwcrypto/sha.h").write_text("""#define SHA1 1
extern "C" void esp_sha(int,const unsigned char*,size_t,unsigned char*);
""")
    for name, source in [
        ("sha", ws / "libsha1/libsha1.c"),
        ("base64", ws / "libb64/cencode.c"),
        ("digest", HERE / "digest.c"),
    ]:
        sp.run(
            ["cc", "-c", "-I" + str(ws), str(source), "-o", str(out / (name + ".o"))],
            check=True,
        )
    idle = SERVER[
        SERVER.index("constexpr uint32_t WS_IDLE_TIMEOUT_MS") : SERVER.index(
            "void closeIdleWsClients"
        )
    ]
    idle += function(SERVER, "void closeIdleWsClients")
    recorder = (
        (HERE / "ws.cpp")
        .read_text()
        .replace("int main()", "uint32_t wsLastActivity[2];\n" + idle + "\nint main()")
    )
    (out / "ws.cpp").write_text(recorder)
    sp.run(
        flags
        + [
            "-DESP32",
            "-DWEBSOCKETS_SERVER_CLIENT_MAX=2",
            "-I" + str(ws),
            ws / "WebSockets.cpp",
            ws / "WebSocketsServer.cpp",
            out / "ws.cpp",
            out / "sha.o",
            out / "digest.o",
            out / "base64.o",
            "-o",
            out / "ws",
        ],
        check=True,
    )
    http(out, web, flags, archive, packages)


def http(out, web, flags, archive, packages):
    parser = (web / "Parsing.cpp").read_text()
    server = (web / "WebServer.cpp").read_text()
    includes = [
        line for line in SERVER.splitlines() if line.startswith('#include "html/')
    ]
    table = SERVER.split("static const XpWebAsset assets[] = ")[1].split(";")[0]
    (out / "Assets.inc").write_text(
        "\n".join(includes) + "\nstatic const XpWebAsset assets[]=" + table + ";\n"
    )
    body = function((ROOT / "src/util/UrlUtils.cpp").read_text(), "bool isForeignHost")
    body += "".join(
        function(parser, sig)
        for sig in (
            "static char *readBytesWithTimeout",
            "bool WebServer::_parseRequest",
            "bool WebServer::_collectHeader",
            "void WebServer::_parseArguments",
            "void WebServer::_uploadWriteByte",
            "int WebServer::_uploadReadByte",
            "bool WebServer::_parseForm(",
            "String WebServer::urlDecode",
            "bool WebServer::_parseFormUploadAborted",
        )
    )
    body += "".join(
        function(server, sig)
        for sig in (
            "void WebServer::handleClient",
            "String WebServer::arg(const",
            "bool WebServer::hasArg",
            "const String WebServer::version",
            "String WebServer::responseCodeToString",
            "void WebServer::sendHeader",
            "void WebServer::_prepareHeader",
            "void WebServer::_clearResponseHeaders",
            "void WebServer::_finalizeResponse",
            "void WebServer::send(int code, const char *content_type, const String",
            "void WebServer::sendContent(const char",
        )
    )
    (out / "Transport.inc").write_text(
        body.replace("::send(int", "::nativeSend(int").replace(
            "::sendContent(const char", "::nativeContent(const char"
        )
    )
    header = next(
        (
            packages / "framework-arduinoespressif32-libs/esp32c3/include/http_parser"
        ).rglob("http_parser.h")
    )
    names = re.findall(
        r"XX\(\d+,\s+(\w+),",
        header.read_text()
        .split("#define HTTP_METHOD_MAP")[1]
        .split("enum http_method")[0],
    )
    (out / "Methods.h").write_text(
        "enum HTTPMethod {" + ",".join("HTTP_" + m for m in names) + ",HTTP_ANY};\n"
        "const char* _http_method_str[]={"
        + ",".join('"' + m + '"' for m in names)
        + "};\n"
        "const char* lookup(HTTPMethod method,const String& uri){\n"
        + "".join(
            f'if(method==HTTP_{m} && uri=="{path}")return "{target(handler, page)}";\n'
            for path, m, handler, page in ROUTES
        )
        + "return nullptr;}\n"
    )
    with (out / "Transport.inc").open("a") as inc:
        inc.write(
            function(
                server,
                "void WebServer::send_P(int code, PGM_P content_type, PGM_P content, size_t",
            ).replace(
                "sendContent(header);", "nativeContent(header.data(),header.size());"
            )
        )
        inc.write(
            function(server, "void WebServer::sendContent_P(PGM_P content, size_t")
        )
    (out / "WebServer.h").write_text("")
    hal = (
        (STUBS / "HalStorage.h")
        .read_text()
        .replace("../../hal_fake_strict.h", "hal_fake_strict.h")
    )
    hal = hal.replace(
        "readFileToStream(const char* p, NetworkClient&) {",
        """readFileToStream(const char* p, NetworkClient& socket) {
        auto& data=oracle::files.at(p);
        socket.p->stream=bytes(data.data(),data.size());
        socket.write(data.data(),data.size());""",
    )
    (out / "HalStorage.h").write_text(hal)
    # Keep the DAV glue and Rust request owners intact. Only its physical calls use fakes.
    sp.run(
        flags
        + [
            "-DPROGMEM=",
            "-Wno-c++11-narrowing",
            "-DXP_SD_FONT_CATALOG",
            *[
                "-I" + str(d)
                for d in (
                    WEB,
                    WEB.parent,
                    ROOT / "src/network",
                    STUBS,
                    ROOT / "src",
                    HERE.parent,
                    ROOT / "rust/crates/xp-ffi/include",
                )
            ],
            HERE / "http.cpp",
            HERE.parent / "cmake/xp_ffi_host.cpp",
            archive,
            "-o",
            out / "http",
        ],
        check=True,
    )


def session(out, packages, archive):
    ws = out / "transport/src"
    network = (
        packages
        / "framework-arduinoespressif32/libraries/Network/src/NetworkClient.cpp"
    )
    source = network.read_text()
    # Keep the retry loop and readBytes deadlines from the pinned NetworkClient.
    timed = (HERE / "Timed.h").read_text()
    for signature in (
        "size_t NetworkClient::write(const uint8_t *buf",
        "size_t NetworkClient::readBytes(char",
    ):
        timed += (
            function(source, signature)
            .replace("NetworkClient::", "")
            .replace("select(", "scriptedSelect(")
            .replace("send(", "scriptedSend(")
            .replace("!_connected", "!connected()")
        )
    constants = "\n".join(
        re.findall(
            r"^#define WIFI_CLIENT_(?:MAX_WRITE_RETRY|SELECT_TIMEOUT_US).*",
            source,
            re.M,
        )
    )
    (out / "Timed.inc").write_text(
        constants + "\n#define log_e(...)\n#define log_w(...)\n" + timed
    )
    idle = (out / "ws.cpp").read_text().split("int main()")[0]
    (out / "Idle.inc").write_text(idle)
    sp.run(
        [
            "c++",
            "-std=c++20",
            "-O1",
            "-include",
            "sys/socket.h",
            "-DSESSION_ORACLE",
            "-DESP32",
            "-DWEBSOCKETS_SERVER_CLIENT_MAX=2",
            "-DPROGMEM=",
            "-Wno-c++11-narrowing",
            "-DXP_SD_FONT_CATALOG",
            *[
                "-I" + str(d)
                for d in (
                    out,
                    HERE,
                    ws,
                    WEB,
                    WEB.parent,
                    ROOT / "src/network",
                    STUBS,
                    ROOT / "src",
                    HERE.parent,
                    ROOT / "rust/crates/xp-ffi/include",
                )
            ],
            ws / "WebSockets.cpp",
            ws / "WebSocketsServer.cpp",
            HERE / "Session.cpp",
            out / "sha.o",
            out / "digest.o",
            out / "base64.o",
            HERE.parent / "cmake/xp_ffi_host.cpp",
            archive,
            "-o",
            out / "native",
        ],
        check=True,
    )


def application(out, archive):
    import sys

    web = ROOT / "test/web_server"
    host = archive.parents[3]
    sys.path.insert(0, str(web))
    from extract import generate

    source = generate(SERVER, (WEB / "CrossPointWebServer.h").read_text())
    cpp = out / "application.cpp"
    cpp.write_text(
        source.replace('#include "Cases.h"', (HERE / "Replay.h").read_text())
    )
    sp.run(
        [
            "c++",
            "-std=c++20",
            "-DXP_SD_FONT_CATALOG",
            "-DPLUGIN_CATALOG_STATUS_TEST",
            "-funsigned-char",
            "-UNDEBUG",
            "-O1",
            *[
                "-I" + str(d)
                for d in (
                    web / "stubs",
                    web,
                    host / "generated/web",
                    ROOT,
                    host / "_deps/arduinojson-src/src",
                    ROOT / "rust/crates/xp-ffi/include",
                )
            ],
            cpp,
            ROOT
            / "freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c",
            HERE.parent / "cmake/xp_ffi_host.cpp",
            archive,
            "-o",
            out / "application",
        ],
        check=True,
    )
