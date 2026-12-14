import { ArrowDownUpIcon, CircleCheckIcon, CircleXIcon, XIcon } from 'lucide-solid';
import { createSignal, For, Match, onMount, Show, Switch } from 'solid-js';
import { JobDetails } from '@/components/JobDetails';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle, Progress, Spinner } from '@/components/ui/misc';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { bytes } from '@/lib/format';
import { cancel, clearFinished, jobs, running, startPolling } from '@/lib/jobs';
import type { Job } from '@/lib/types';
import { activeUploads, cancelUpload, clearUploads, uploads } from '@/lib/uploads';

function progress(job: Job) {
  if (!job.total) return null;
  return Math.min(100, (job.done / job.total) * 100);
}

function amount(job: Job) {
  if (job.unit === 'items') return job.total ? `${job.done} of ${job.total}` : `${job.done}`;
  return job.total ? `${bytes(job.done)} of ${bytes(job.total)}` : bytes(job.done);
}

/** The Tasks button in the header: uploads and server tasks with their progress. */
export function JobsMenu() {
  onMount(startPolling);

  const busy = () => running().length + activeUploads().length;
  const hasFinished = () =>
    jobs().some((job) => job.state !== 'running') || uploads().some((item) => !['waiting', 'sending'].includes(item.state));

  const [menu, setMenu] = createSignal(false);
  const [details, setDetails] = createSignal(false);
  const [chosen, setChosen] = createSignal<string | null>(null);

  function show(job: Job) {
    setChosen(job.id);
    setMenu(false);
    setDetails(true);
  }

  function clear() {
    void clearFinished();
    clearUploads();
  }

  return (
    <>
      <Popover open={menu()} onOpenChange={setMenu} placement="bottom-end">
        <PopoverTrigger
          as={(p: Record<string, unknown>) => (
            <Button {...p} variant="ghost" size="sm" aria-label="Transfers and tasks">
              <Show when={busy()} fallback={<ArrowDownUpIcon />}>
                <Spinner />
              </Show>
              <span class="hidden sm:inline">Tasks</span>
              <Show when={busy()}>
                <Badge variant="secondary" class="tabular-nums">
                  {busy()}
                </Badge>
              </Show>
            </Button>
          )}
        />
        <PopoverContent class="w-96 p-0">
          <div class="flex items-center justify-between border-b px-4 py-3">
            <p class="text-sm font-medium">Tasks</p>
            <Show when={hasFinished()}>
              <Button variant="ghost" size="xs" onClick={clear}>
                Clear finished
              </Button>
            </Show>
          </div>
          <div class="max-h-96 overflow-y-auto">
            <Show
              when={jobs().length || uploads().length}
              fallback={
                <Empty class="py-8">
                  <EmptyHeader>
                    <EmptyTitle>Nothing running</EmptyTitle>
                    <EmptyDescription>Copies, uploads and archives show their progress here.</EmptyDescription>
                  </EmptyHeader>
                </Empty>
              }
            >
              <ul class="divide-y">
                <For each={[...uploads()].reverse()}>
                  {(item) => {
                    const active = () => item.state === 'sending' || item.state === 'waiting';
                    return (
                      <li class="flex flex-col gap-1.5 px-4 py-3">
                        <div class="flex items-center gap-2">
                          <Switch fallback={<CircleXIcon class="text-destructive size-3.5" />}>
                            <Match when={active()}>
                              <Spinner class="size-3.5" />
                            </Match>
                            <Match when={item.state === 'done' || item.state === 'skipped'}>
                              <CircleCheckIcon class="text-muted-foreground size-3.5" />
                            </Match>
                          </Switch>
                          <p class="min-w-0 flex-1 truncate text-sm" title={item.name}>
                            Upload {item.name}
                          </p>
                          <Show when={active()}>
                            <Button variant="ghost" size="icon-xs" aria-label="Cancel" onClick={() => cancelUpload(item)}>
                              <XIcon />
                            </Button>
                          </Show>
                        </div>
                        <Show when={item.state === 'sending'}>
                          <Progress value={item.size ? (item.sent / item.size) * 100 : 100} />
                        </Show>
                        <p class="text-muted-foreground text-xs">
                          <Switch fallback={`${bytes(item.sent)} of ${bytes(item.size)}`}>
                            <Match when={item.state === 'failed'}>{item.error}</Match>
                            <Match when={item.state === 'skipped'}>Skipped: a file with that name is already there.</Match>
                            <Match when={item.state === 'cancelled'}>Cancelled</Match>
                            <Match when={item.state === 'waiting'}>Waiting · {bytes(item.size)}</Match>
                          </Switch>
                        </p>
                      </li>
                    );
                  }}
                </For>
                <For each={jobs()}>
                  {(job) => (
                    <li class="flex flex-col gap-1.5 px-4 py-3">
                      <div class="flex items-center gap-2">
                        <Switch fallback={<CircleXIcon class="text-destructive size-3.5" />}>
                          <Match when={job.state === 'running'}>
                            <Spinner class="size-3.5" />
                          </Match>
                          <Match when={job.state === 'done'}>
                            <CircleCheckIcon class="text-muted-foreground size-3.5" />
                          </Match>
                        </Switch>
                        <button type="button" class="min-w-0 flex-1 truncate text-left text-sm" title={job.title} onClick={() => show(job)}>
                          {job.title}
                        </button>
                        <Show when={job.state === 'running'}>
                          <Button variant="ghost" size="icon-xs" aria-label={`Cancel ${job.title}`} onClick={() => void cancel(job)}>
                            <XIcon />
                          </Button>
                        </Show>
                      </div>
                      <Show when={job.state === 'running' && progress(job) !== null}>
                        <Progress value={progress(job)!} />
                      </Show>
                      <div class="flex items-center gap-2">
                        <p class="text-muted-foreground min-w-0 flex-1 truncate text-xs">
                          <Show when={job.state === 'running'} fallback={job.message}>
                            {amount(job)}
                            {job.now ? ` · ${job.now}` : ''}
                          </Show>
                        </p>
                        <Button variant="link" size="xs" class="h-auto shrink-0 p-0" onClick={() => show(job)}>
                          Details
                        </Button>
                      </div>
                      <Show when={job.errors.length}>
                        <ul class="text-destructive max-h-20 overflow-y-auto text-xs">
                          <For each={job.errors.slice(0, 5)}>{(problem) => <li class="break-all">{problem}</li>}</For>
                          <Show when={job.errors.length > 5}>
                            <li>and {job.errors.length - 5} more</li>
                          </Show>
                        </ul>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </div>
        </PopoverContent>
      </Popover>
      <JobDetails id={chosen()} open={details()} onOpenChange={setDetails} />
    </>
  );
}
