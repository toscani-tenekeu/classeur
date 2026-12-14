import { createMemo, createRoot } from 'solid-js';
import { createStore, produce } from 'solid-js/store';
import { toast } from '@/components/ui/sonner';
import { api, ApiError, messageOf } from './api';

export interface Upload {
  key: number;
  name: string;
  dir: string;
  size: number;
  sent: number;
  state: 'waiting' | 'sending' | 'done' | 'failed' | 'cancelled' | 'skipped';
  error: string | null;
}

export type Conflict = 'rename' | 'overwrite' | 'skip';

const [state, setState] = createStore<{ list: Upload[] }>({ list: [] });

export const uploads = () => state.list;
export const activeUploads = createRoot(() =>
  createMemo(() => state.list.filter((item) => item.state === 'waiting' || item.state === 'sending')),
);

const CHUNK = 8 * 1024 * 1024;
let counter = 0;
type Queued = { key: number; file: File; relative: string; dir: string; conflict: Conflict; done: (dir: string) => void };
const queue: Queued[] = [];
const stopped = new Set<number>();
let busy = false;

const find = (key: number) => state.list.find((item) => item.key === key);
const update = (key: number, change: Partial<Upload>) => setState('list', (item) => item.key === key, change);

async function send(job: Queued) {
  const { key, file } = job;
  update(key, { state: 'sending' });
  const started = await api<{ id: string | null; skipped: boolean }>('/upload', {
    method: 'POST',
    body: { dir: job.dir, relative: job.relative, size: file.size, conflict: job.conflict },
  });
  if (started.skipped || !started.id) {
    update(key, { state: 'skipped' });
    return;
  }
  const id = started.id;
  for (let offset = 0; offset < file.size || (offset === 0 && file.size === 0); offset += CHUNK) {
    if (stopped.has(key)) {
      await api(`/upload/${id}`, { method: 'DELETE' }).catch(() => undefined);
      update(key, { state: 'cancelled' });
      return;
    }
    if (file.size === 0) break;
    const part = file.slice(offset, offset + CHUNK);
    let attempt = 0;
    // A dropped connection is retried a few times before giving up.
    for (;;) {
      try {
        const response = await fetch(`/api/upload/${id}?offset=${offset}`, {
          method: 'PUT',
          body: part,
          headers: { 'Content-Type': 'application/octet-stream' },
        });
        if (!response.ok) {
          const data = await response.json().catch(() => null);
          throw new ApiError(data?.message ?? 'The upload failed.', response.status);
        }
        break;
      } catch (failure) {
        attempt += 1;
        if (attempt >= 3 || (failure instanceof ApiError && failure.status < 500 && failure.status !== 0)) throw failure;
        await new Promise((resolve) => setTimeout(resolve, 1500 * attempt));
      }
    }
    update(key, { sent: Math.min(file.size, offset + part.size) });
  }
  await api(`/upload/${id}/finish`, { method: 'POST', body: {} });
  update(key, { sent: file.size, state: 'done' });
}

async function pump() {
  if (busy) return;
  busy = true;
  const touched = new Map<string, (dir: string) => void>();
  while (queue.length) {
    const job = queue.shift()!;
    if (stopped.has(job.key)) {
      update(job.key, { state: 'cancelled' });
      continue;
    }
    try {
      await send(job);
    } catch (failure) {
      update(job.key, { state: 'failed', error: messageOf(failure) });
    }
    touched.set(job.dir, job.done);
  }
  busy = false;
  const failed = state.list.filter((item) => item.state === 'failed').length;
  const done = state.list.filter((item) => item.state === 'done').length;
  if (failed) toast.error(`${failed} ${failed === 1 ? 'upload' : 'uploads'} failed.`);
  else if (done) toast.success(done === 1 ? 'Upload finished.' : `${done} uploads finished.`);
  for (const [dir, done] of touched) done(dir);
}

export function enqueue(dir: string, files: { file: File; relative: string }[], conflict: Conflict, done: (dir: string) => void) {
  setState(
    'list',
    produce((list) => {
      for (const { file, relative } of files) {
        const key = ++counter;
        list.push({ key, name: relative, dir, size: file.size, sent: 0, state: 'waiting', error: null });
        queue.push({ key, file, relative, dir, conflict, done });
      }
    }),
  );
  void pump();
}

export function cancelUpload(item: Upload) {
  stopped.add(item.key);
  if (find(item.key)?.state === 'waiting') update(item.key, { state: 'cancelled' });
}

export function clearUploads() {
  setState('list', (list) => list.filter((item) => item.state === 'waiting' || item.state === 'sending'));
}

/** Reads files and whole folders from a drop, keeping the folder structure. */
export async function filesFromDrop(transfer: DataTransfer): Promise<{ file: File; relative: string }[]> {
  const entries = [...transfer.items]
    .map((item) => (item.kind === 'file' ? item.webkitGetAsEntry?.() : null))
    .filter((entry): entry is FileSystemEntry => Boolean(entry));
  if (!entries.length) return [...transfer.files].map((file) => ({ file, relative: file.name }));

  const out: { file: File; relative: string }[] = [];
  async function visit(entry: FileSystemEntry, prefix: string) {
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject));
      out.push({ file, relative: `${prefix}${entry.name}` });
    } else if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      for (;;) {
        const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch.length) break;
        for (const child of batch) await visit(child, `${prefix}${entry.name}/`);
      }
    }
  }
  for (const entry of entries) await visit(entry, '');
  return out;
}
