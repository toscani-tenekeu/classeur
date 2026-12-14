import { createEffect, createSignal, For, on, Show } from 'solid-js';
import { FileIcon } from '@/components/FileIcon';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Spinner, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/misc';
import { toast } from '@/components/ui/sonner';
import { api, messageOf, post } from '@/lib/api';
import { parentOf } from '@/lib/files';
import { bytes } from '@/lib/format';
import { track } from '@/lib/jobs';
import type { ArchiveListing, Job } from '@/lib/types';

export function ArchiveDialog(props: { open: boolean; onOpenChange: (open: boolean) => void; path: string | null }) {
  const [listing, setListing] = createSignal<ArchiveListing | null>(null);
  const [error, setError] = createSignal('');

  createEffect(
    on(
      () => props.open,
      async (open) => {
        if (!open || !props.path) return;
        setListing(null);
        setError('');
        try {
          setListing(await api<ArchiveListing>(`/fs/archive?path=${encodeURIComponent(props.path)}`));
        } catch (failure) {
          setError(messageOf(failure));
        }
      },
    ),
  );

  async function extract() {
    if (!props.path) return;
    try {
      track(await post<Job>('/fs/extract', { path: props.path }));
      props.onOpenChange(false);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogContent class="flex max-h-[90svh] flex-col sm:max-w-3xl">
        <DialogHeader>
          <DialogTitle class="pr-6 break-all">{props.path?.split('/').at(-1)}</DialogTitle>
          <DialogDescription>
            <Show when={listing()} fallback="Reading the archive…">
              {(found) => (
                <>
                  {found().count} {found().count === 1 ? 'item' : 'items'}, {bytes(found().total)} once extracted. It is extracted into{' '}
                  <span class="font-mono">{parentOf(found().path)}</span>; nothing there is overwritten.
                </>
              )}
            </Show>
          </DialogDescription>
        </DialogHeader>
        <Show
          when={!error()}
          fallback={
            <Alert variant="destructive">
              <AlertDescription>{error()}</AlertDescription>
            </Alert>
          }
        >
          <Show
            when={listing()}
            fallback={
              <div class="flex justify-center py-10">
                <Spinner />
              </div>
            }
          >
            {(found) => (
              <div class="bg-muted/40 h-[55svh] overflow-auto rounded-md">
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead>Name</TableHead>
                      <TableHead class="text-right">Size</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    <For each={found().entries}>
                      {(entry) => (
                        <TableRow>
                          <TableCell class="w-full max-w-0">
                            <span class="flex items-center gap-2">
                              <FileIcon entry={{ name: entry.name, kind: entry.directory ? 'directory' : 'file', targetKind: null }} size={18} />
                              <span class="truncate font-mono text-xs" title={entry.name}>
                                {entry.name}
                              </span>
                            </span>
                          </TableCell>
                          <TableCell class="text-right tabular-nums">{entry.directory ? '' : bytes(entry.size)}</TableCell>
                        </TableRow>
                      )}
                    </For>
                  </TableBody>
                </Table>
                <Show when={found().truncated}>
                  <p class="text-muted-foreground p-3 text-sm">Only the first 2000 items are listed.</p>
                </Show>
              </div>
            )}
          </Show>
        </Show>
        <DialogFooter>
          <Button variant="outline" onClick={() => props.onOpenChange(false)}>
            Close
          </Button>
          <Button disabled={!listing()} onClick={extract}>
            Extract here
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
