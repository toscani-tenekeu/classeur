import { DownloadIcon, PencilIcon, RefreshCwIcon } from 'lucide-solid';
import { createEffect, createSignal, Match, on, Show, Switch } from 'solid-js';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button, buttonVariants } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Spinner } from '@/components/ui/misc';
import { api, messageOf } from '@/lib/api';
import { downloadUrl, type Opener, rawUrl } from '@/lib/files';
import { bytes } from '@/lib/format';
import type { Entry } from '@/lib/types';

export function PreviewDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  entry: Entry | null;
  opener: Opener;
  onEdit: (path: string) => void;
}) {
  const [lines, setLines] = createSignal<string[] | null>(null);
  const [error, setError] = createSignal('');
  const [loading, setLoading] = createSignal(false);
  const isText = () => props.opener === 'text' || props.opener === 'other';

  async function loadTail() {
    if (!props.entry) return;
    setLoading(true);
    setError('');
    try {
      setLines((await api<{ lines: string[] }>(`/fs/tail?path=${encodeURIComponent(props.entry.path)}&lines=1000`)).lines);
    } catch (failure) {
      setError(messageOf(failure));
    }
    setLoading(false);
  }

  createEffect(
    on(
      () => props.open,
      (open) => {
        setLines(null);
        if (open && isText()) void loadTail();
      },
    ),
  );

  return (
    <Dialog open={props.open && !!props.entry} onOpenChange={props.onOpenChange}>
      <Show when={props.entry}>
        {(entry) => (
          <DialogContent class="flex max-h-[90svh] flex-col sm:max-w-4xl">
            <DialogHeader>
              <DialogTitle class="pr-6 break-all">{entry().name}</DialogTitle>
              <DialogDescription>
                {bytes(entry().size)}
                <Show when={isText()}> · the last 1000 lines</Show>
              </DialogDescription>
            </DialogHeader>

            <div class="min-h-0 flex-1">
              <Switch
                fallback={
                  <Show
                    when={!error()}
                    fallback={
                      <Alert variant="destructive">
                        <AlertDescription>{error()}</AlertDescription>
                      </Alert>
                    }
                  >
                    <Show
                      when={lines()}
                      fallback={
                        <div class="flex justify-center py-10">
                          <Spinner />
                        </div>
                      }
                    >
                      <div class="bg-muted h-[60svh] overflow-auto rounded-md">
                        <pre class="p-3 font-mono text-xs leading-relaxed break-all whitespace-pre-wrap">{lines()!.join('\n') || 'The file is empty.'}</pre>
                      </div>
                    </Show>
                  </Show>
                }
              >
                <Match when={props.opener === 'image'}>
                  <img src={rawUrl(entry().path)} alt={entry().name} class="bg-muted mx-auto max-h-[70svh] rounded-md object-contain" />
                </Match>
                <Match when={props.opener === 'video'}>
                  <video src={rawUrl(entry().path)} controls class="max-h-[70svh] w-full rounded-md bg-black" />
                </Match>
                <Match when={props.opener === 'audio'}>
                  <audio src={rawUrl(entry().path)} controls class="w-full" />
                </Match>
                <Match when={props.opener === 'pdf'}>
                  <iframe src={rawUrl(entry().path)} title={entry().name} class="h-[70svh] w-full rounded-md border" />
                </Match>
              </Switch>
            </div>

            <div class="flex flex-wrap justify-end gap-2">
              <Show when={isText()}>
                <Button variant="outline" disabled={loading()} onClick={loadTail}>
                  <RefreshCwIcon data-icon="inline-start" />
                  Reload
                </Button>
              </Show>
              <Show when={props.opener === 'text'}>
                <Button variant="outline" onClick={() => props.onEdit(entry().path)}>
                  <PencilIcon data-icon="inline-start" />
                  Edit
                </Button>
              </Show>
              <a href={downloadUrl(entry().path)} download="" class={buttonVariants()}>
                <DownloadIcon data-icon="inline-start" />
                Download
              </a>
            </div>
          </DialogContent>
        )}
      </Show>
    </Dialog>
  );
}
