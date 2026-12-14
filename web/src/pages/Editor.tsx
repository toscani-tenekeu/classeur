import { useBeforeLeave, useNavigate, useSearchParams } from '@solidjs/router';
import { ArrowLeftIcon, DownloadIcon, LockIcon, RefreshCwIcon, SaveIcon, TriangleAlertIcon, WrapTextIcon } from 'lucide-solid';
import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from 'solid-js';
import { CodeEditor, type EditorHandle } from '@/components/CodeEditor';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button, buttonVariants } from '@/components/ui/button';
import { Card } from '@/components/ui/card';
import {
  AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/dialog';
import { Skeleton, Spinner } from '@/components/ui/misc';
import { toast } from '@/components/ui/sonner';
import { api, ApiError, messageOf } from '@/lib/api';
import { downloadUrl, nameOf, parentOf } from '@/lib/files';
import { bytes } from '@/lib/format';
import { createStored } from '@/lib/resource';
import type { TextFile } from '@/lib/types';

export default function Editor() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const path = () => (typeof params.path === 'string' ? params.path : '');

  const [file, setFile] = createSignal<TextFile | null>(null);
  const [error, setError] = createSignal('');
  const [draft, setDraft] = createSignal('');
  const [saving, setSaving] = createSignal(false);
  const [wrap, setWrap] = createStored('classeur.wrap', false);
  const [conflict, setConflict] = createSignal(false);
  const [sensitiveConfirm, setSensitiveConfirm] = createSignal(false);
  const [leaveTo, setLeaveTo] = createSignal<(() => void) | null>(null);
  let editor: EditorHandle | undefined;

  const dirty = () => file() !== null && draft() !== file()!.content;
  const readOnly = () => !file()?.writable;

  async function load() {
    setError('');
    try {
      const result = await api<TextFile>(`/fs/text?path=${encodeURIComponent(path())}`);
      setFile(result);
      setDraft(result.content);
      editor?.replace(result.content);
      document.title = `${nameOf(result.path)} · Classeur`;
    } catch (failure) {
      setError(messageOf(failure));
      setFile(null);
    }
  }

  async function save(force = false) {
    const current = file();
    if (!current || readOnly() || saving()) return;
    if (!dirty()) return;
    if (current.sensitive && !force) {
      setSensitiveConfirm(true);
      return;
    }
    setSensitiveConfirm(false);
    setSaving(true);
    try {
      const content = draft();
      const result = await api<{ modified: number; size: number }>('/fs/text', {
        method: 'PUT',
        body: { path: current.path, content, modified: current.modified },
      });
      setFile({ ...current, content, modified: result.modified, size: result.size });
      toast.success('Saved.');
    } catch (failure) {
      if (failure instanceof ApiError && failure.status === 409) setConflict(true);
      else toast.error(messageOf(failure));
    }
    setSaving(false);
  }

  /** Saves over a version someone else changed, after the user agreed. */
  async function overwrite() {
    setConflict(false);
    const current = file();
    if (!current) return;
    const latest = await api<TextFile>(`/fs/text?path=${encodeURIComponent(current.path)}`).catch(() => null);
    if (latest) setFile({ ...current, modified: latest.modified });
    await save(true);
  }

  async function reload() {
    setConflict(false);
    await load();
  }

  createEffect(on(path, () => void load()));

  const beforeUnload = (event: BeforeUnloadEvent) => {
    if (dirty()) event.preventDefault();
  };
  onMount(() => window.addEventListener('beforeunload', beforeUnload));
  onCleanup(() => window.removeEventListener('beforeunload', beforeUnload));

  useBeforeLeave((event) => {
    if (!dirty() || event.defaultPrevented) return;
    event.preventDefault();
    setLeaveTo(() => () => event.retry(true));
  });

  function leave() {
    const go = leaveTo();
    setLeaveTo(null);
    go?.();
  }

  const back = () => navigate(`/files?path=${encodeURIComponent(parentOf(path()))}`);

  return (
    <>
      <div class="flex flex-wrap items-center gap-2">
        <Button variant="outline" size="icon" aria-label="Back to the folder" onClick={back}>
          <ArrowLeftIcon />
        </Button>
        <div class="min-w-0 flex-1">
          <p class="truncate font-medium">
            {nameOf(path())}
            <Show when={dirty()}>
              <Badge variant="secondary" class="ml-1">
                Not saved
              </Badge>
            </Show>
            <Show when={readOnly() && file()}>
              <Badge variant="outline" class="ml-1">
                <LockIcon /> Read only
              </Badge>
            </Show>
          </p>
          <p class="text-muted-foreground truncate font-mono text-xs">
            {parentOf(path())}
            <Show when={file()}> · {bytes(file()!.size)}</Show>
          </p>
        </div>
        <Button variant={wrap() ? 'secondary' : 'outline'} size="sm" aria-pressed={wrap()} aria-label="Wrap long lines" onClick={() => setWrap(!wrap())}>
          <WrapTextIcon data-icon="inline-start" /> Wrap
        </Button>
        <a href={downloadUrl(path())} download="" class={buttonVariants({ variant: 'outline', size: 'sm' })}>
          <DownloadIcon data-icon="inline-start" /> Download
        </a>
        <Button variant="outline" size="sm" onClick={() => (dirty() ? setConflict(true) : void reload())}>
          <RefreshCwIcon data-icon="inline-start" /> Reload
        </Button>
        <Button size="sm" disabled={!dirty() || readOnly() || saving()} onClick={() => save()}>
          <Show when={saving()} fallback={<SaveIcon data-icon="inline-start" />}>
            <Spinner data-icon="inline-start" />
          </Show>
          Save
        </Button>
      </div>

      <Show when={file()?.sensitive}>
        <Alert>
          <TriangleAlertIcon />
          <AlertTitle>The server depends on this file</AlertTitle>
          <AlertDescription>
            A mistake here can lock you out or stop the server from starting. Keep an SSH session open while you test the change.
            <Show when={/sudoers|sshd_config/.test(file()!.path)}> Classeur checks this file with its own program before saving and refuses a broken version.</Show>
          </AlertDescription>
        </Alert>
      </Show>
      <Show when={file()?.protected}>
        <Alert>
          <LockIcon />
          <AlertDescription>{file()!.protected}</AlertDescription>
        </Alert>
      </Show>
      <Show when={error()}>
        <Alert variant="destructive">
          <AlertTitle>The file cannot be opened here</AlertTitle>
          <AlertDescription>
            {error()}{' '}
            <a href={downloadUrl(path())} download="" class={buttonVariants({ variant: 'link', class: 'h-auto p-0' })}>
              Download it instead
            </a>
          </AlertDescription>
        </Alert>
      </Show>

      <Card class="min-h-[60svh] flex-1 overflow-hidden py-0">
        <Show
          when={file()}
          keyed
          fallback={
            <Show when={!error()}>
              <div class="flex flex-col gap-2 p-4">
                <For each={Array.from({ length: 12 }, (_, index) => index + 1)}>
                  {(index) => <Skeleton class="h-4" style={{ width: `${40 + ((index * 37) % 55)}%` }} />}
                </For>
              </div>
            </Show>
          }
        >
          {(current) => (
            <CodeEditor
              ref={(handle) => (editor = handle)}
              content={current.content}
              filename={current.path}
              readOnly={readOnly()}
              wrap={wrap()}
              onChange={setDraft}
              onSave={() => void save()}
            />
          )}
        </Show>
      </Card>

      <AlertDialog open={sensitiveConfirm()} onOpenChange={setSensitiveConfirm}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Save {nameOf(path())}?</AlertDialogTitle>
            <AlertDialogDescription>
              The server depends on this file. If the new version is wrong, you may not be able to sign in or the server may not start. Make sure you have
              another way in, such as an open SSH session or your provider’s console.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <Button onClick={() => save(true)}>Save</Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog open={conflict()} onOpenChange={setConflict}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{dirty() ? 'Your changes and the file on the server differ' : 'Reload the file?'}</AlertDialogTitle>
            <AlertDialogDescription>
              {dirty()
                ? 'The file may have changed on the server since you opened it. Reloading shows the server’s version and drops your changes. Saving anyway replaces the server’s version with yours.'
                : 'The editor shows the version on the server.'}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <Button variant="outline" onClick={reload}>
              Reload and drop my changes
            </Button>
            <Show when={dirty() && !readOnly()}>
              <Button onClick={overwrite}>Save mine anyway</Button>
            </Show>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog open={!!leaveTo()} onOpenChange={(open) => !open && setLeaveTo(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Leave without saving?</AlertDialogTitle>
            <AlertDialogDescription>Your changes to {nameOf(path())} will be lost.</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Stay</AlertDialogCancel>
            <Button variant="destructive" onClick={leave}>
              Leave
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
