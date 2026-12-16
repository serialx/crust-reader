# Branches and publication

Integration and pull requests target `develop`. Check the branch, status
and remote URLs before working. Remote names alone do not identify the
public Crust repository.

- A worker commits only on its own branch in its own worktree. Never push,
  open a pull request, merge or rebase `develop` as a worker.
- Stage only the unit's files. Preserve unrelated edits and ignored personal
  configuration. Never use bare `git stash`. If necessary, name the stash
  and specify the paths. Check the diff and status before committing.
- Use a short, descriptive subject. Keep unrelated cleanup separate.
  Omit co-author and generated-by trailers.
- The coordinator integrates passing work into `develop`. Recheck any
  result invalidated by integration. Push only on the maintainer's explicit
  instruction, after verifying the destination and revision.
- Crust follows CrossPoint releases without a fixed schedule. Never send
  Crust code upstream as it is. Agents never open issues or pull requests
  upstream. The maintainer may contribute fixes or ideas separately.
  Follow the [maintainer procedure](../../docs/contributing/development-workflow.md#publication)
  for releases.
