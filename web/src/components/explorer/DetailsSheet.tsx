import { CircleCheckIcon, CircleDashedIcon, CircleHelpIcon, ExternalLinkIcon, TriangleAlertIcon } from 'lucide-solid';
import { createEffect, createSignal, For, Match, on, onCleanup, Show, Switch } from 'solid-js';
import { StatusBadge } from '@/components/StatusBadge';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button, buttonVariants } from '@/components/ui/button';
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from '@/components/ui/dialog';
import { Skeleton, Spinner } from '@/components/ui/misc';
import { api, messageOf } from '@/lib/api';
import { symbolic, typeLabel } from '@/lib/files';
import { bytes, dateTime } from '@/lib/format';
import type { Details, FileUse } from '@/lib/types';

const GIT_LABEL = { tracked: 'kept in git', untracked: 'not committed to git', ignored: 'ignored by git' } as const;

export function DetailsSheet(props: { open: boolean; onOpenChange: (open: boolean) => void; path: string | null }) {
  const [details, setDetails] = createSignal<Details | null>(null);
  const [error, setError] = createSignal('');
  const [size, setSize] = createSignal<number | null>(null);
  const [measuring, setMeasuring] = createSignal(false);

  // Where a file is used: a website, an old release, a project or a program. Checked when the panel opens;
  // closing it or choosing another file stops the check on the server.
  const [use, setUse] = createSignal<FileUse | null>(null);
  const [useError, setUseError] = createSignal('');
  const [checking, setChecking] = createSignal(false);
  let checkAbort: AbortController | null = null;

  async function checkUse(path: string) {
    checkAbort?.abort();
    const abort = new AbortController();
    checkAbort = abort;
    setChecking(true);
    try {
      setUse(await api<FileUse>(`/fs/usage?path=${encodeURIComponent(path)}`, { signal: abort.signal }));
    } catch (failure) {
      if (!abort.signal.aborted) setUseError(messageOf(failure));
    }
    if (checkAbort === abort) setChecking(false);
  }

  createEffect(
    on([() => props.open, () => props.path], async ([visible, path]) => {
      checkAbort?.abort();
      setChecking(false);
      setUse(null);
      setUseError('');
      if (!visible || !path) return;
      setDetails(null);
      setError('');
      setSize(null);
      try {
        const result = await api<Details>(`/fs/details?path=${encodeURIComponent(path)}`);
        setDetails(result);
        if (result.kind === 'file') void checkUse(path);
      } catch (failure) {
        setError(messageOf(failure));
      }
    }),
  );
  onCleanup(() => checkAbort?.abort());

  async function measure() {
    if (!props.path) return;
    setMeasuring(true);
    try {
      setSize((await api<{ size: number }>(`/fs/size?path=${encodeURIComponent(props.path)}`)).size);
    } catch (failure) {
      setError(messageOf(failure));
    }
    setMeasuring(false);
  }

  const Row = (row: { label: string; children: unknown }) => (
    <>
      <dt class="text-muted-foreground">{row.label}</dt>
      <dd>{row.children as never}</dd>
    </>
  );

  return (
    <Sheet open={props.open} onOpenChange={props.onOpenChange}>
      <SheetContent class="w-full gap-0 sm:max-w-md">
        <SheetHeader>
          <SheetTitle class="break-all">{details()?.name ?? 'Details'}</SheetTitle>
          <SheetDescription class="font-mono text-xs break-all">{props.path}</SheetDescription>
        </SheetHeader>
        <div class="flex flex-col gap-4 overflow-y-auto px-4 pb-6">
          <Show when={error()}>
            <Alert variant="destructive">
              <AlertDescription>{error()}</AlertDescription>
            </Alert>
          </Show>
          <Show
            when={details()}
            fallback={
              <Show when={!error()}>
                <div class="flex flex-col gap-2">
                  <For each={Array(8)}>{() => <Skeleton class="h-5" />}</For>
                </div>
              </Show>
            }
          >
            {(info) => (
              <>
                <Show when={info().sensitive}>
                  <Alert>
                    <TriangleAlertIcon />
                    <AlertDescription>The server depends on this. A mistake here can lock you out.</AlertDescription>
                  </Alert>
                </Show>
                <dl class="grid grid-cols-[8rem_1fr] gap-x-3 gap-y-2.5 text-sm">
                  <Row label="Type">{typeLabel(info())}</Row>
                  <Show when={info().target}>
                    <dt class="text-muted-foreground">Points to</dt>
                    <dd class="font-mono text-xs break-all">{info().target}</dd>
                  </Show>
                  <dt class="text-muted-foreground">Size</dt>
                  <dd class="flex items-center gap-2">
                    <Show
                      when={info().kind === 'directory'}
                      fallback={
                        <>
                          {bytes(info().size)} <span class="text-muted-foreground">({info().size.toLocaleString()} bytes)</span>
                        </>
                      }
                    >
                      <Show
                        when={size() !== null}
                        fallback={
                          <Button variant="outline" size="xs" disabled={measuring()} onClick={measure}>
                            <Show when={measuring()}>
                              <Spinner data-icon="inline-start" />
                            </Show>
                            Measure
                          </Button>
                        }
                      >
                        <span>{bytes(size()!)}</span>
                      </Show>
                    </Show>
                  </dd>
                  <dt class="text-muted-foreground">Permissions</dt>
                  <dd class="font-mono">
                    {info().mode} · {symbolic(info().mode)}
                  </dd>
                  <Row label="Owner">
                    {info().owner} <span class="text-muted-foreground">({info().uid})</span>
                  </Row>
                  <Row label="Group">
                    {info().group} <span class="text-muted-foreground">({info().gid})</span>
                  </Row>
                  <Row label="Modified">{dateTime(info().modified)}</Row>
                  <Row label="Status changed">{dateTime(info().changed)}</Row>
                  <Row label="Last opened">{dateTime(info().accessed)}</Row>
                  <Show when={info().created}>
                    <Row label="Created">{dateTime(info().created!)}</Row>
                  </Show>
                  <dt class="text-muted-foreground">Inode</dt>
                  <dd class="font-mono">
                    {info().inode} · {info().links} {info().links === 1 ? 'link' : 'links'}
                  </dd>
                  <Row label="Can be changed">
                    {info().writable ? 'Yes' : 'No'}
                    {info().removable ? '' : ', cannot be removed'}
                  </Row>
                </dl>

                <Show when={info().kind === 'file'}>
                  <section class="flex flex-col gap-2 border-t pt-4">
                    <h3 class="text-sm font-medium">Where it is used</h3>
                    <Show
                      when={use()}
                      fallback={
                        <Show
                          when={checking()}
                          fallback={
                            <Show when={useError()}>
                              <p class="text-muted-foreground text-sm">{useError()}</p>
                            </Show>
                          }
                        >
                          <div class="text-muted-foreground flex items-center gap-2 text-sm">
                            <Spinner />
                            Checking websites, projects and programs…
                          </div>
                        </Show>
                      }
                    >
                      {(found) => (
                        <>
                          <StatusBadge tone={found().use === 'used' ? 'good' : found().use === 'maybe' ? 'warn' : 'idle'} class="self-start">
                            <Switch fallback={<CircleDashedIcon />}>
                              <Match when={found().use === 'used'}>
                                <CircleCheckIcon />
                              </Match>
                              <Match when={found().use === 'maybe'}>
                                <CircleHelpIcon />
                              </Match>
                            </Switch>
                            {found().label}
                          </StatusBadge>
                          <ul class="text-muted-foreground flex list-disc flex-col gap-1 pl-5 text-sm">
                            <For each={found().reasons}>{(reason) => <li class="break-words">{reason}</li>}</For>
                          </ul>
                          <Show when={found().project}>
                            {(project) => (
                              <p class="text-sm">
                                Project <span class="font-mono text-xs break-all">{project().root}</span>
                                <Show when={project().git}>
                                  <span class="text-muted-foreground">, {GIT_LABEL[project().git!]}</span>
                                </Show>
                              </p>
                            )}
                          </Show>
                          <Show when={found().site}>
                            {(site) => (
                              <a href={site().url} target="_blank" rel="noreferrer noopener" class={buttonVariants({ variant: 'outline', size: 'sm', class: 'self-start' })}>
                                <ExternalLinkIcon data-icon="inline-start" />
                                Open on {site().name}
                              </a>
                            )}
                          </Show>
                          <Show when={found().references.length}>
                            <div class="flex flex-col gap-1">
                              <p class="text-sm">
                                Referred to in <span class="text-muted-foreground">({found().referenceCount})</span>
                              </p>
                              <ul class="bg-muted max-h-40 overflow-y-auto rounded-md p-3 font-mono text-xs">
                                <For each={found().references}>
                                  {(entry) => (
                                    <li class="break-all">
                                      {entry.file}
                                      <span class="text-muted-foreground">:{entry.line}</span>
                                    </li>
                                  )}
                                </For>
                              </ul>
                            </div>
                          </Show>
                        </>
                      )}
                    </Show>
                  </section>
                </Show>
              </>
            )}
          </Show>
        </div>
      </SheetContent>
    </Sheet>
  );
}
