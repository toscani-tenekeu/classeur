# Contributing to Classeur

Thanks for helping. Small, focused pull requests are the easiest to review.

## Before you start

- Open an issue first for anything bigger than a bug fix, so we can agree on the approach.
- One change per pull request. Link the issue with `Closes #N`.

## Development

You need [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```sh
(cd web && bun install && bun run build)   # build the interface once
(cd server && cargo run -- serve)          # API and interface on http://127.0.0.1:7080
(cd web && bun run dev)                    # interface with hot reload, proxying /api
```

Before opening a pull request, make sure these pass:

```sh
(cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
(cd web && bun run typecheck && bun run build)
```

## Releases

Pull request titles follow [Conventional Commits](https://www.conventionalcommits.org), for example
`fix(server): refuse empty names`. To ship a change, bump the version in the same pull request with
`scripts/bump.sh patch|minor|major` and fill in its `CHANGELOG.md` section. Merging it publishes the
release, with the programs for x86-64 and ARM64 attached.

## Rules for changes

- Every action that changes or removes something must ask for confirmation.
- Never weaken the protected folders and files (system folders, `sudoers`, `sshd_config`, `fstab`).
- Run system programs with an explicit argument list, never through a shell.
- Build the interface from the components in `web/src/components/ui`, and keep the LitePanel look: colours come from the tokens in `web/src/style.css`, file icons from `FileIcon`.
- Keep user-facing text short and plain.

## Pull requests

- Describe what changed and how you tested it.
- Screenshots help for interface changes.
