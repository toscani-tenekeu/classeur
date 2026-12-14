import { createEffect, createSignal, on, Show } from 'solid-js';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Field, FieldError, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Spinner } from '@/components/ui/misc';

export function NameDialog(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: string;
  label: string;
  initial: string;
  confirm: string;
  /** Select the name without its extension, the way desktop file managers do on rename. */
  selectStem?: boolean;
  submit: (name: string) => Promise<void>;
}) {
  const [name, setName] = createSignal('');
  const [error, setError] = createSignal('');
  const [busy, setBusy] = createSignal(false);

  createEffect(
    on(
      () => props.open,
      (open) => {
        if (!open) return;
        setName(props.initial);
        setError('');
        queueMicrotask(() =>
          requestAnimationFrame(() => {
            const element = document.getElementById('item-name') as HTMLInputElement | null;
            element?.focus();
            const dot = props.initial.lastIndexOf('.');
            element?.setSelectionRange(0, props.selectStem && dot > 0 ? dot : props.initial.length);
          }),
        );
      },
    ),
  );

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const value = name().trim();
    if (!value) return setError('Give a name.');
    if (value.includes('/')) return setError('A name cannot contain a slash.');
    setBusy(true);
    setError('');
    try {
      await props.submit(value);
      props.onOpenChange(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : 'It did not work.');
    }
    setBusy(false);
  }

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogContent class="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{props.title}</DialogTitle>
          <DialogDescription>{props.description}</DialogDescription>
        </DialogHeader>
        <form id="name-form" onSubmit={save}>
          <Field data-invalid={!!error() || undefined}>
            <FieldLabel for="item-name">{props.label}</FieldLabel>
            <Input id="item-name" value={name()} onValue={setName} autocomplete="off" spellcheck={false} aria-invalid={!!error()} />
            <Show when={error()}>
              <FieldError>{error()}</FieldError>
            </Show>
          </Field>
        </form>
        <DialogFooter>
          <Button variant="outline" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" form="name-form" disabled={busy()}>
            <Show when={busy()}>
              <Spinner data-icon="inline-start" />
            </Show>
            {props.confirm}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
