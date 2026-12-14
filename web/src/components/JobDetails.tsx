import { useNavigate } from '@solidjs/router';
import { FolderOpenIcon } from 'lucide-solid';
import { createMemo, For, Show } from 'solid-js';
import { StatusBadge } from '@/components/StatusBadge';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Progress } from '@/components/ui/misc';
import { bytes, dateTime, elapsed } from '@/lib/format';
import { cancel, jobs } from '@/lib/jobs';
import { createNow } from '@/lib/resource';

const STATE = { running: 'Running', done: 'Done', failed: 'Finished with problems', cancelled: 'Cancelled' } as const;

export function JobDetails(props: { id: string | null; open: boolean; onOpenChange: (open: boolean) => void }) {
  const navigate = useNavigate();
  const now = createNow();
  const job = createMemo(() => jobs().find((item) => item.id === props.id) ?? null);

  const tone = () => {
    const state = job()?.state;
    return state === 'done' ? 'good' : state === 'failed' ? 'bad' : state === 'running' ? 'warn' : 'idle';
  };
  const spent = () => {
    const item = job();
    return item ? (item.finishedAt ?? now()) - item.startedAt : 0;
  };
  const progress = () => {
    const item = job();
    return item?.total ? Math.min(100, (item.done / item.total) * 100) : null;
  };
  const amount = () => {
    const item = job();
    if (!item) return '';
    if (item.unit === 'items') return item.total ? `${item.done} of ${item.total} items` : `${item.done} items`;
    return item.total ? `${bytes(item.done)} of ${bytes(item.total)}` : bytes(item.done);
  };
  /** Bytes a second so far, for copies, moves, downloads and archives. */
  const speed = () => {
    const item = job();
    if (!item || item.unit !== 'bytes' || spent() < 2000 || !item.done) return null;
    return `${bytes(item.done / (spent() / 1000))}/s`;
  };
  const left = () => {
    const item = job();
    if (!item || item.state !== 'running' || !item.total || item.done <= 0 || item.done >= item.total || spent() < 3000) return null;
    return `about ${elapsed((spent() / item.done) * (item.total - item.done))} left`;
  };

  function openFolder(folder: string) {
    props.onOpenChange(false);
    navigate(`/files?path=${encodeURIComponent(folder)}`);
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <Show when={job()}>
        {(item) => (
          <DialogContent class="sm:max-w-xl">
            <DialogHeader>
              <DialogTitle class="pr-6 break-words">{item().title}</DialogTitle>
              <DialogDescription class="flex flex-wrap items-center gap-x-3 gap-y-1">
                <StatusBadge tone={tone()}>{STATE[item().state]}</StatusBadge>
                <span>Started {dateTime(item().startedAt)}</span>
                <span>
                  {item().state === 'running' ? 'Running for' : 'Took'} {elapsed(spent())}
                </span>
              </DialogDescription>
            </DialogHeader>

            <div class="flex min-w-0 flex-col gap-4">
              <Show
                when={item().state === 'running'}
                fallback={
                  <Show when={item().message}>
                    <p class="text-sm break-words">{item().message}</p>
                  </Show>
                }
              >
                <div class="flex flex-col gap-2">
                  <Show when={progress() !== null}>
                    <Progress value={progress()!} />
                  </Show>
                  <p class="text-muted-foreground flex flex-wrap gap-x-3 text-sm tabular-nums">
                    <span>{amount()}</span>
                    <Show when={speed()}>
                      <span>{speed()}</span>
                    </Show>
                    <Show when={left()}>
                      <span>{left()}</span>
                    </Show>
                  </p>
                  <Show when={item().now}>
                    <p class="truncate font-mono text-xs" title={item().now ?? ''}>
                      {item().now}
                    </p>
                  </Show>
                </div>
              </Show>

              <Show when={item().errors.length}>
                <div class="flex flex-col gap-1">
                  <p class="text-sm font-medium">Problems ({item().errors.length})</p>
                  <ul class="text-destructive bg-muted max-h-48 overflow-y-auto rounded-md border p-3 text-xs">
                    <For each={item().errors}>{(problem) => <li class="break-all">{problem}</li>}</For>
                  </ul>
                </div>
              </Show>

              <Show when={item().folders.length}>
                <div class="flex flex-col gap-1">
                  <p class="text-sm font-medium">Folders</p>
                  <ul class="flex flex-col gap-1">
                    <For each={item().folders}>
                      {(folder) => (
                        <li>
                          <Button variant="link" size="sm" class="h-auto p-0 font-mono text-xs" onClick={() => openFolder(folder)}>
                            <FolderOpenIcon data-icon="inline-start" />
                            {folder}
                          </Button>
                        </li>
                      )}
                    </For>
                  </ul>
                </div>
              </Show>
            </div>

            <Show when={item().state === 'running'}>
              <DialogFooter>
                <Button variant="destructive" onClick={() => void cancel(item())}>
                  Cancel task
                </Button>
              </DialogFooter>
            </Show>
          </DialogContent>
        )}
      </Show>
    </Dialog>
  );
}
