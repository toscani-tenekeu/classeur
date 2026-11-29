# Contributing to Classeur

Thanks for helping. Small, focused pull requests are the easiest to review.

## Before you start

- Open an issue first for anything bigger than a bug fix, so we can agree on the approach.
- One change per pull request. Link the issue with `Closes #N`.

## Development

```sh
bun install && (cd web && bun install)
bun run build          # build the interface once
bun run dev:server     # API on http://127.0.0.1:7080
bun run dev:web        # interface with hot reload
```

Before opening a pull request, make sure `bun run build` passes.

## Rules for changes

- Every action that changes or removes something must ask for confirmation.
- Never weaken the protected folders and files (system folders, `sudoers`, `sshd_config`, `fstab`).
- Run system programs with an explicit argument list, never through a shell.
- Use shadcn-vue components (add them with the CLI; don't hand-edit generated ones).
- Keep user-facing text short and plain.

## Pull requests

- Describe what changed and how you tested it.
- Screenshots help for interface changes.
