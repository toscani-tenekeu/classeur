import { createEffect, createSignal } from 'solid-js';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Field, FieldDescription, FieldGroup, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { toast } from '@/components/ui/sonner';
import { messageOf, post } from '@/lib/api';
import { track } from '@/lib/jobs';
import type { Job } from '@/lib/types';

export function FetchDialog(props: { open: boolean; onOpenChange: (open: boolean) => void; dir: string }) {
  const [url, setUrl] = createSignal('');
  const [name, setName] = createSignal('');

  createEffect(() => {
    if (!props.open) return;
    setUrl('');
    setName('');
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    try {
      track(await post<Job>('/fs/fetch', { url: url().trim(), dir: props.dir, name: name().trim() }));
      props.onOpenChange(false);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogContent class="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>Download from a web address</DialogTitle>
          <DialogDescription>
            The server downloads the file straight into <span class="text-foreground font-mono break-all">{props.dir}</span>. Nothing passes through your
            computer.
          </DialogDescription>
        </DialogHeader>
        <form id="fetch-form" onSubmit={start}>
          <FieldGroup>
            <Field>
              <FieldLabel for="fetch-url">Address</FieldLabel>
              <Input id="fetch-url" type="url" value={url()} onValue={setUrl} placeholder="https://example.com/file.tar.gz" autocomplete="off" required />
            </Field>
            <Field>
              <FieldLabel for="fetch-name">Save as</FieldLabel>
              <Input id="fetch-name" value={name()} onValue={setName} placeholder="Name taken from the address" autocomplete="off" />
              <FieldDescription>Leave empty to keep the name from the address.</FieldDescription>
            </Field>
          </FieldGroup>
        </form>
        <DialogFooter>
          <Button variant="outline" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" form="fetch-form" disabled={!url().trim()}>
            Download
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
