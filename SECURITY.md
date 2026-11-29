# Security

## Supported versions

Only the latest version gets security fixes. Update with **Settings → Install update**.

## Reporting a vulnerability

Please don't open a public issue. Report it privately through [GitHub security advisories](https://github.com/toscani-tenekeu/classeur/security/advisories/new).

Include the version, the steps to reproduce and the impact. You'll get an answer within a few days, and credit in the release notes if you want it.

## Design notes

- Classeur runs as root so it can manage every file. Every destructive action asks for confirmation, and deleted items go to a 30-day trash.
- System folders can't be changed, and files that can lock you out are checked before they're saved.
- Previews of uploaded files are sandboxed, so a file can't run code in your session.
- Use HTTPS when Classeur is reachable from the Internet (see the README).
