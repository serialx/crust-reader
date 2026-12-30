# Branches and publication

Integration and pull requests target `develop`. Check the branch, status
and remote URLs before working. Remote names alone do not identify the
public Crust repository (`serialx/crust-reader`).

## Every agent

- Commit only on your own branch. In a worktree made for you, that is the
  branch it came with; create a branch only when you start on `develop`. Never push, never open or close a pull request, never merge or
  rebase `develop`, unless the maintainer told you to in this task.
- Stage only the unit's files. Preserve unrelated edits and ignored personal
  configuration. Check the diff and status before committing.
- Never use bare `git stash`. To set work aside, make a temporary commit,
  or use a named stash limited to listed paths.
- One purpose per commit, with a short subject such as `fix: …`, `perf: …`
  or `docs: …`. Keep unrelated cleanup separate. No co-author or
  generated-by trailers.
- If commit signing fails because the key is not available, commit with
  `--no-gpg-sign` for that command only and say so in the hand-back. Do not
  change the Git configuration.
- Keep build output, logs and reports out of commits.

## Coordinator

- Merge passing work into `develop` and repeat any check that the merge
  could have invalidated.
- Push only on the maintainer's explicit instruction, after verifying the
  destination and the revision. An instruction to push covers that push
  only.
  There is one standing instruction, given on 30 December 2026: after the
  batch tier has passed, push each confirmed step to `develop` of the public
  repository. Verify the destination and the revision before each push,
  and read the result of the CI run of that push. If that run fails, do
  not confirm the next step until a run of that commit or of a repair
  commit passes. A tag, a release, a release candidate and every other
  branch still need the maintainer's instruction each time.
- Remove the worktree and branch of a merged unit. Copy the transcript first and
  skip locked worktrees, see [VM evidence and waits](testing-debugging.md#vm-evidence-and-waits).

## Upstream and releases

Crust follows CrossPoint releases without a fixed schedule. Crust code is
not sent upstream as it is. Agents never open issues or pull requests on
CrossPoint; the maintainer may contribute fixes or ideas there separately.
Releases follow the [maintainer procedure](../../docs/contributing/development-workflow.md#publication).
