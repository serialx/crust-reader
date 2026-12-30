# Contributing to Crust Reader

Anyone can open an issue or pull request. Check for duplicates and describe
the device, firmware version, steps, expected result and actual result.
Use a small public example that others can reproduce. Remove credentials,
private filenames and personal data from logs and pictures.

For a change, start a branch from `develop`. Keep the diff focused and
target `develop`. Include the reason, how to reproduce the result and any
checks you could not run. See [testing](testing-debugging.md) and
[governance](../../GOVERNANCE.md). You can open a pull request without
hardware results. The [agent workflow](../../AGENTS.md) describes how work
is integrated.

## Publication

This procedure is for the maintainer. See the
[version validator](../../.github/scripts/validate-release-version.sh#L5),
[candidate workflow](../../.github/workflows/release_candidate.yml#L4)
and [stable workflow](../../.github/workflows/release.yml#L4).

1. Set the base to `M.m.p-crust.n`. Match the CrossPoint version and start
   the Crust revision at 1 for each version. Verify the configured base,
   push the integrated commit to `serialx/crust-reader` and confirm the
   workflows are on the default branch. Before tagging a candidate or stable
   release, require a passing hosted CI run for that exact revision. Check
   that the `release-image` job itself passed. Record the revision and run.
   Do not repeat passed jobs by hand.
2. For a candidate, append `rc` to the tag only. For example, tag the chosen
   commit `2.1.0-crust.1rc` and push that tag. Run **Compile Release Candidate**
   once at the tag with `release_name=2.1.0-crust.1`. Record the run ID, verify
   its head SHA against the tag and wait for every job to pass.
3. Download that run's artifacts into a fresh directory. For each board in
   the [matrix](../../.github/workflows/release_candidate.yml#L16), check the
   binary is nonempty and copy `crust-<base>-<board>.bin` to
   `crust-<tag>-<board>.bin`. Copy `release-license/LICENSE` as `LICENSE`.
   Use only those artifacts. Publish at the verified tag with the base as
   title, release notes, pre-release on and latest off. Verify it is public,
   marked pre-release and has ten binaries including
   `crust-<tag>-x3-x4.bin`, plus the license.
4. For stable, create a **new** release on the chosen stable commit with the
   exact base tag, pre-release off and latest on. Never promote the candidate
   or reuse its binaries. Publish from an account that triggers Actions.
   On publication, **Compile Release** builds firmware for all ten boards
   from the tag and attaches each file and `LICENSE`. If a board fails to
   build, the run fails and names the board. The workflow still attaches
   the other files. The run keeps `firmware.elf` and `firmware.map` of each
   board for 90 days as the artifact `elf-map-<tag>-<board>`. If keeping them
   fails, that job fails and its file is attached all the same.
   To fill in missing files on a published stable release,
   run **Compile Release** manually with its tag. It never replaces a file.
   Verify the tag and build, then check for ten `crust-<tag>-<board>.bin`
   files and `LICENSE`. See [update behaviour](../crust-differences.md#updates).
