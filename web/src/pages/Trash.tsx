import { RotateCcwIcon, Trash2Icon } from 'lucide-solid';
import { createMemo, createSignal, For, Show } from 'solid-js';
import { FileIcon } from '@/components/FileIcon';
import { LoadError } from '@/components/LoadError';
import { Button } from '@/components/ui/button';
import { Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import {
  AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/dialog';
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle, Skeleton, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/misc';
import { toast } from '@/components/ui/sonner';
import { messageOf, post } from '@/lib/api';
import { parentOf } from '@/lib/files';
import { bytes, dateTime } from '@/lib/format';
import { createApiResource } from '@/lib/resource';
import type { TrashItem } from '@/lib/types';

export default function Trash() {
  const { data, error, refresh } = createApiResource<TrashItem[]>('/trash');
  const [selected, setSelected] = createSignal(new Set<string>());
  const [pending, setPending] = createSignal<'delete' | 'empty' | null>(null);

  const chosen = createMemo(() => (data() ?? []).filter((item) => selected().has(item.id)));
  const total = createMemo(() => (data() ?? []).reduce((sum, item) => sum + item.size, 0));
  const allSelected = createMemo(() => !!data()?.length && chosen().length === data()!.length);

  function toggle(item: TrashItem, on: boolean) {
    const next = new Set(selected());
    if (on) next.add(item.id);
    else next.delete(item.id);
    setSelected(next);
  }

  async function restore(items: TrashItem[]) {
    try {
      const result = await post<{ restored: string[]; failed: { path: string; message: string }[] }>('/trash/restore', {
        ids: items.map((item) => item.id),
      });
      if (result.restored.length) {
        toast.success(result.restored.length === 1 ? `Restored to ${result.restored[0]}.` : `${result.restored.length} items restored.`);
      }
      for (const failure of result.failed.slice(0, 3)) toast.error(`${failure.path}: ${failure.message}`);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    setSelected(new Set<string>());
    await refresh();
  }

  async function purge() {
    const mode = pending();
    setPending(null);
    try {
      const result =
        mode === 'empty'
          ? await post<{ removed: number; freed: number }>('/trash/empty')
          : await post<{ removed: number; freed: number }>('/trash/delete', { ids: chosen().map((item) => item.id) });
      toast.success(`${result.removed} removed for good, ${bytes(result.freed)} freed.`);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    setSelected(new Set<string>());
    await refresh();
  }

  return (
    <>
      <LoadError message={error()} />
      <Card>
        <CardHeader>
          <CardTitle>Trash</CardTitle>
          <CardDescription>
            Deleted items wait here for 30 days, then they are removed for good.
            <Show when={data()?.length}>
              {' '}
              {data()!.length} {data()!.length === 1 ? 'item' : 'items'}, {bytes(total())}.
            </Show>
          </CardDescription>
          <CardAction class="flex gap-2">
            <Show
              when={chosen().length}
              fallback={
                <Show when={data()?.length}>
                  <Button variant="outline" size="sm" onClick={() => setPending('empty')}>
                    Empty the trash
                  </Button>
                </Show>
              }
            >
              <Button variant="outline" size="sm" onClick={() => restore(chosen())}>
                <RotateCcwIcon data-icon="inline-start" /> Restore {chosen().length}
              </Button>
              <Button variant="outline" size="sm" onClick={() => setPending('delete')}>
                <Trash2Icon data-icon="inline-start" /> Delete for good
              </Button>
            </Show>
          </CardAction>
        </CardHeader>
        <CardContent>
          <Show
            when={data()}
            fallback={
              <div class="flex flex-col gap-2">
                <For each={Array(5)}>{() => <Skeleton class="h-10" />}</For>
              </div>
            }
          >
            {(items) => (
              <Show
                when={items().length}
                fallback={
                  <Empty>
                    <EmptyHeader>
                      <EmptyTitle>The trash is empty</EmptyTitle>
                      <EmptyDescription>Items you delete in Classeur come here first, unless you choose to delete them for good.</EmptyDescription>
                    </EmptyHeader>
                  </Empty>
                }
              >
                <Table>
                  <TableHeader>
                    <TableRow>
                      <TableHead class="w-10">
                        <Checkbox
                          checked={allSelected()}
                          aria-label="Select all"
                          onChange={() => setSelected(allSelected() ? new Set<string>() : new Set(items().map((item) => item.id)))}
                        />
                      </TableHead>
                      <TableHead>Name</TableHead>
                      <TableHead class="text-right">Size</TableHead>
                      <TableHead>Deleted</TableHead>
                      <TableHead class="w-28" />
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    <For each={items()}>
                      {(item) => (
                        <TableRow data-state={selected().has(item.id) ? 'selected' : undefined}>
                          <TableCell>
                            <Checkbox checked={selected().has(item.id)} aria-label={`Select ${item.name}`} onChange={(on) => toggle(item, on)} />
                          </TableCell>
                          <TableCell class="w-full max-w-0">
                            <span class="flex items-center gap-2">
                              <FileIcon entry={{ name: item.name, kind: item.directory ? 'directory' : 'file', targetKind: null }} size={20} />
                              <span class="min-w-0">
                                <span class="block truncate font-medium">{item.name}</span>
                                <span class="text-muted-foreground block truncate font-mono text-xs">{parentOf(item.original)}</span>
                              </span>
                            </span>
                          </TableCell>
                          <TableCell class="text-right tabular-nums">{bytes(item.size)}</TableCell>
                          <TableCell class="text-muted-foreground whitespace-nowrap">{dateTime(item.deletedAt)}</TableCell>
                          <TableCell class="text-right">
                            <Button variant="outline" size="xs" onClick={() => restore([item])}>
                              Restore
                            </Button>
                          </TableCell>
                        </TableRow>
                      )}
                    </For>
                  </TableBody>
                </Table>
              </Show>
            )}
          </Show>
        </CardContent>
      </Card>

      <AlertDialog open={!!pending()} onOpenChange={(open) => !open && setPending(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {pending() === 'empty' ? 'Empty the trash?' : `Delete ${chosen().length} ${chosen().length === 1 ? 'item' : 'items'} for good?`}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {bytes(pending() === 'empty' ? total() : chosen().reduce((sum, item) => sum + item.size, 0))} will be freed. This cannot be undone.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <Button variant="destructive" onClick={purge}>
              Delete for good
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
