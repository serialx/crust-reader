"""Keep the cold-build action order on repeated default check builds."""
Import("env")  # noqa: F821 - supplied by PlatformIO/SCons
env = globals()["env"]

# PROGNAME changes from program to firmware after pre scripts. PlatformIO
# delays AddPostAction on missing files only. With existing files its metrics
# and factory actions would precede our deferred descriptor and BIN updates.
# The builders now exist, so put our actions first on their SCons executors
# whether PlatformIO has already registered its own actions or queued them.
for target, action in env.get("CRUST_CHECK_ACTIONS", {}).items():
    env.File(target).get_executor().post_actions.insert(0, env.Action(action))

if env.get("CRUST_CHECK_ARCHIVE"):
    env.Depends("$BUILD_DIR/${PROGNAME}.elf", env["CRUST_CHECK_ARCHIVE"])

# A cached ELF bypasses all link actions. Run the pairing step even on
# no-op builds, after any CMake compiler probes and before size checks.
if env.get("ARDUINO_LIB_COMPILE_FLAG") != "Build" and env.get("PIOENV"):
    import sys
    from pathlib import Path
    sys.path.insert(0, env.subst("$PROJECT_DIR/scripts"))
    from link_map import pair_map

    program = env.File("$BUILD_DIR/${PROGNAME}.elf")
    linked = []

    def mark_link(target, source, env):
        linked.append(True)

    def restore_map(target, source, env):
        cache = Path(env.subst("$BUILD_CACHE_DIR") or env.subst("$BUILD_DIR")) / "link-maps"
        pair_map(Path(program.get_abspath()), cache / program.get_cachedir_bsig(), bool(linked))

    program.get_executor().add_post_action(env.VerboseAction(mark_link, "Recording firmware link"))
    maps = env.Alias("firmware_map", program, env.VerboseAction(restore_map, "Pairing link map with ELF"))
    env.AlwaysBuild(maps)
    env.NoCache(maps)
    env.Requires(env.Alias("checkprogsize"), maps)
    env.Alias("buildprog", maps)
