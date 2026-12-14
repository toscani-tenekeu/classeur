// Builds the interface into dist/ and gzips it, ready for the Rust binary to embed.
//
// Classeur 0.x updated itself by running `bun run build --outDir dist-next` after a git pull. From 1.0 the
// whole program is one binary, so that path stops here with a message the old panel shows to the user.
import { spawnSync } from 'node:child_process';

if (process.argv.slice(2).includes('--outDir')) {
  console.log(
    'Classeur 1.0 is a single program now: run the installer again to upgrade (your files and settings are kept): curl -fsSL https://raw.githubusercontent.com/toscani-tenekeu/classeur/main/install.sh | sudo bash',
  );
  process.exit(1);
}

for (const [command, ...args] of [
  ['bunx', 'tsc', '-b'],
  ['bunx', 'vite', 'build'],
  ['bun', 'scripts/finish.ts'],
]) {
  const result = spawnSync(command!, args, { stdio: 'inherit' });
  if (result.status !== 0) process.exit(result.status ?? 1);
}
