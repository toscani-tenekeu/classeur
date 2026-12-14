import { createEffect, createSignal, Show } from 'solid-js';
import { Button } from '@/components/ui/button';
import {
  AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/components/ui/dialog';
import { LABEL_CLASS } from '@/components/ui/field';
import { RadioGroup } from '@/components/ui/radio-group';
import { toast } from '@/components/ui/sonner';
import { messageOf, post } from '@/lib/api';
import { nameOf } from '@/lib/files';
import { track } from '@/lib/jobs';
import type { Job } from '@/lib/types';

const OPTIONS = [
  { value: 'rename', label: 'Keep both', description: 'The new one gets a number, like “report (2).pdf”.' },
  { value: 'overwrite', label: 'Replace it', description: 'The existing one goes to the trash, where it can be restored.' },
  { value: 'skip', label: 'Skip it' },
];

export function TransferDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  op: 'copy' | 'move';
  paths: string[];
  destination: string;
  onStarted?: () => void;
}) {
  const [conflict, setConflict] = createSignal('rename');
  createEffect(() => {
    if (props.open) setConflict('rename');
  });

  async function start() {
    props.onOpenChange(false);
    try {
      const job = await post<Job>('/fs/transfer', { op: props.op, paths: props.paths, destination: props.destination, conflict: conflict() });
      track(job);
      props.onStarted?.();
    } catch (failure) {
      toast.error(messageOf(failure));
    }
  }

  return (
    <AlertDialog open={props.open} onOpenChange={props.onOpenChange}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>
            {props.op === 'copy' ? 'Copy' : 'Move'} {props.paths.length === 1 ? nameOf(props.paths[0]!) : `${props.paths.length} items`}?
          </AlertDialogTitle>
          <AlertDialogDescription>
            {props.op === 'copy' ? 'A copy is made in' : 'The items leave their folder and go to'}{' '}
            <span class="text-foreground font-mono break-all">{props.destination}</span>.
            <Show when={props.op === 'move'}> Programs that use them at their current place will no longer find them.</Show>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <fieldset class="flex flex-col gap-3">
          <legend class={LABEL_CLASS + ' mb-3'}>When an item with the same name is already there</legend>
          <RadioGroup value={conflict()} onChange={setConflict} options={OPTIONS} />
        </fieldset>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button onClick={start}>{props.op === 'copy' ? 'Copy' : 'Move'}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
