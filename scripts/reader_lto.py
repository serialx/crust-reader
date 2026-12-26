"""Keep native relocations for the port gate alongside GCC's release LTO data."""

from pathlib import Path

Import("env")  # noqa: F821
env = globals()["env"]
root = Path(env.subst("$PROJECT_DIR")).resolve()
sources = tuple(root / directory for directory in ("src", "lib", "freeink-sdk"))
deps = Path(env.subst("$PROJECT_LIBDEPS_DIR/$PIOENV")).resolve()
sources += (deps / "Arduino-wolfSSL", deps / "NimBLE-Arduino")


# Preserve the audited sleep, storage, render and transport call boundaries.
ordinary = {
    "ActivityManager.cpp", "main.cpp", "SleepDisplay.cpp", "SleepFiles.cpp", "SleepRows.cpp", "ViewerHints.cpp",
    "Bitmap.cpp", "GfxRenderer.cpp", "qrcode.c", "Logging.cpp", "BoundedLog.cpp",
    "HalStorage.cpp", "SDCardManager.cpp", "HttpTransfer.cpp", "HttpText.cpp",
}


def reader_object(build_env, node):
    if not hasattr(node, "srcnode"):
        return node
    source = Path(node.srcnode().get_abspath()).resolve()
    if source.suffix not in {".c", ".cc", ".cpp"} or not any(
        source.is_relative_to(directory) for directory in sources
    ):
        return node
    # patch_wolfssl.py must see the original input-buffer source node.
    if source.name in ordinary or source == deps / "Arduino-wolfSSL/src/src/internal.c":
        return node
    variant = build_env.Clone()
    variant.Append(CCFLAGS=["-flto=8", "-ffat-lto-objects", "--param=large-stack-frame=1024", "--param=large-stack-frame-growth=25"])
    return variant.Object(node)


if env.subst("$PIOENV") in {"gh_release", "gh_release_rc"}:
    env.AddBuildMiddleware(reader_object)
    env["XP_READER_LTO"] = True
