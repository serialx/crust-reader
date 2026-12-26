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
