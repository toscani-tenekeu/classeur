import { createEffect, createSignal, For, Show } from 'solid-js';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
  AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/dialog';
import { Field, FieldDescription, FieldLabel } from '@/components/ui/field';
import { toast } from '@/components/ui/sonner';
import { messageOf, post } from '@/lib/api';
import { nameOf } from '@/lib/files';
import { track } from '@/lib/jobs';
import type { BatchResult, Job } from '@/lib/types';

export function DeleteDialog(props: { open: boolean; onOpenChange: (open: boolean) => void; paths: string[]; onDone?: () => void }) {
  const [permanent, setPermanent] = createSignal(false);
  createEffect(() => {
    if (props.open) setPermanent(false);
  });

  async function run() {
    const paths = props.paths;
    props.onOpenChange(false);
    try {
      if (permanent()) {
        track(await post<Job>('/fs/delete', { paths }));
      } else {
        const result = await post<BatchResult & { moved: number }>('/fs/trash', { paths });
        if (result.moved) toast.success(result.moved === 1 ? 'Moved to the trash.' : `${result.moved} items moved to the trash.`);
        if (result.failed.length) {
          toast.error(`${result.failed.length} could not be moved to the trash.`, {
            description: result.failed
              .slice(0, 3)
              .map((item) => `${nameOf(item.path)}: ${item.message}`)
              .join('\n'),
          });
        }
      }
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    props.onDone?.();
  }

  return (
    <AlertDialog open={props.open} onOpenChange={props.onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete {props.paths.length === 1 ? nameOf(props.paths[0]!) : `${props.paths.length} items`}?</AlertDialogTitle>
          <AlertDialogDescription>
            {permanent()
              ? 'The items and everything inside them are removed for good. They cannot be brought back.'
              : 'The items go to the trash. You can restore them for 30 days; after that they are removed for good.'}{' '}
            A program or website that uses them will stop working.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <ul class="bg-muted max-h-36 overflow-y-auto rounded-md p-3 font-mono text-xs break-all">
          <For each={props.paths.slice(0, 20)}>{(path) => <li>{path}</li>}</For>
          <Show when={props.paths.length > 20}>
            <li class="text-muted-foreground font-sans">and {props.paths.length - 20} more</li>
          </Show>
        </ul>
        <Field orientation="horizontal">
          <Checkbox checked={permanent()} onChange={setPermanent} aria-label="Delete permanently" />
          <div class="flex flex-col gap-1">
            <FieldLabel>Delete permanently</FieldLabel>
            <FieldDescription>Skip the trash and free the space now.</FieldDescription>
          </div>
        </Field>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button variant="destructive" onClick={run}>
            {permanent() ? 'Delete permanently' : 'Move to trash'}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
