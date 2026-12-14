// Gzips every built file next to itself (index.html → index.html.gz). The server embeds only the .gz copies.
import { readdirSync, readFileSync, statSync, unlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

const dist = new URL('../dist', import.meta.url).pathname;

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

let count = 0;
let size = 0;
for (const file of walk(dist)) {
  if (file.endsWith('.gz')) {
    unlinkSync(file);
    continue;
  }
  const packed = gzipSync(readFileSync(file), { level: 9 });
  writeFileSync(`${file}.gz`, packed);
  count += 1;
  size += packed.length;
}
console.log(`finish: ${count} files gzipped, ${Math.round(size / 1024)} KB to embed.`);
