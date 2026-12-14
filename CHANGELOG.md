# Changelog

Every release is published from this file: `scripts/bump.sh` adds a section, and
merging a pull request that changes `VERSION` publishes `vX.Y.Z` with that
section as its notes.

## 1.0.2 (2026-12-14)

### Added
- A GitHub icon on the Settings page opens the Classeur repository.

## 1.0.1 (2026-12-14)

### Fixed
- The selected item in the side bar no longer has a red mark or rounded corners: it is shown by a plain background.

## 1.0.0 (2026-12-14)

Classeur is rewritten as one static Rust program with a SolidJS interface inside.
Every feature of 0.2.1 is kept, and the data folder is read as it is.

### Changed
- The server, the command line and the installer are one Rust program, built for x86-64 and ARM64. Nothing is built on the server any more, and Bun is no longer needed.
- The interface is rewritten in SolidJS, with the look and the folder and file icons of the LitePanel file manager (Archivo and Martian Mono fonts, colour by file type).
- New commands: `classeur install`, `classeur uninstall [--purge]`, `classeur passwd` and `classeur version`. `install.sh` now only downloads and checks the program, then runs `classeur install`.
- Updates download the release program for your processor and check its checksum, instead of pulling and building the source.
- Releases are published automatically with the programs attached when the version changes on `main`.

### Upgrading from 0.x
- The 0.x updater cannot install this version. Run the install script once more:
  `curl -fsSL https://raw.githubusercontent.com/toscani-tenekeu/classeur/main/install.sh | sudo bash`
- It keeps the folder, address, port and public address already in use, and everything in `data/` (password, sessions, settings, trash and activity). It removes the old source code and switches the service to the new program.

## 0.2.1

Last version built with Bun and Vue.
