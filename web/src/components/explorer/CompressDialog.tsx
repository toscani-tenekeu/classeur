import { createEffect, createSignal } from 'solid-js';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Field, FieldGroup, FieldLabel, LABEL_CLASS } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { RadioGroup } from '@/components/ui/radio-group';
import { toast } from '@/components/ui/sonner';
import { messageOf, post } from '@/lib/api';
import { nameOf, parentOf } from '@/lib/files';
import { track } from '@/lib/jobs';
import type { Job } from '@/lib/types';

const FORMATS = [
  { value: 'zip', label: 'zip', description: 'Opens on any computer.' },
  { value: 'tar.gz', label: 'tar.gz', description: 'The usual choice on Linux. Keeps permissions and owners.' },
  { value: 'tar.xz', label: 'tar.xz', description: 'Smaller, but slower to make.' },
];

export function CompressDialog(props: { open: boolean; onOpenChange: (open: boolean) => void; paths: string[] }) {
  const [name, setName] = createSignal('');
  const [format, setFormat] = createSignal('zip');

  createEffect(() => {
    if (!props.open) return;
    setName(props.paths.length === 1 ? nameOf(props.paths[0]!) : nameOf(parentOf(props.paths[0] ?? '/')) || 'archive');
    setFormat('zip');
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    try {
      track(await post<Job>('/fs/compress', { paths: props.paths, name: name(), format: format() }));
      props.onOpenChange(false);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogContent class="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Compress {props.paths.length === 1 ? nameOf(props.paths[0]!) : `${props.paths.length} items`}</DialogTitle>
          <DialogDescription>The archive is made in the same folder. The originals stay as they are.</DialogDescription>
        </DialogHeader>
        <form id="compress-form" onSubmit={start}>
          <FieldGroup>
            <Field>
              <FieldLabel for="archive-name">Archive name</FieldLabel>
              <Input id="archive-name" value={name()} onValue={setName} autocomplete="off" spellcheck={false} />
            </Field>
            <fieldset class="flex flex-col gap-3">
              <legend class={LABEL_CLASS + ' mb-3'}>Format</legend>
              <RadioGroup value={format()} onChange={setFormat} options={FORMATS} />
            </fieldset>
          </FieldGroup>
        </form>
        <DialogFooter>
          <Button variant="outline" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" form="compress-form" disabled={!name().trim()}>
            Compress
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
