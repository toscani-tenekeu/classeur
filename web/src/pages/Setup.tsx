import { A, useNavigate, useSearchParams } from '@solidjs/router';
import { createSignal, Show } from 'solid-js';
import { AuthCard } from '@/components/AuthCard';
import { buttonVariants, Button } from '@/components/ui/button';
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Spinner } from '@/components/ui/misc';
import { messageOf, post } from '@/lib/api';
import { setSignedIn } from '@/lib/session';

export default function Setup() {
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const token = String(params.token ?? '');
  const [password, setPassword] = createSignal('');
  const [repeat, setRepeat] = createSignal('');
  const [error, setError] = createSignal(token ? '' : 'Open the setup link exactly as it was printed when Classeur was installed.');
  const [busy, setBusy] = createSignal(false);

  const mismatch = () => repeat().length > 0 && repeat() !== password();
  const ready = () => token && password().length >= 10 && repeat() === password();

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await post('/setup', { token, password: password() });
      setSignedIn(true);
      navigate('/', { replace: true });
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <AuthCard title="Set up Classeur" description="Choose the admin password. It replaces the one generated during installation.">
      <form onSubmit={submit}>
        <FieldGroup>
          <Field>
            <FieldLabel for="new-password">Password</FieldLabel>
            <Input id="new-password" type="password" autocomplete="new-password" autofocus required minLength={10} value={password()} onValue={setPassword} />
            <FieldDescription>At least 10 characters.</FieldDescription>
          </Field>
          <Field data-invalid={mismatch() || undefined}>
            <FieldLabel for="repeat-password">Repeat password</FieldLabel>
            <Input id="repeat-password" type="password" autocomplete="new-password" required value={repeat()} onValue={setRepeat} aria-invalid={mismatch()} />
            <Show when={mismatch()}>
              <FieldError>The two passwords do not match.</FieldError>
            </Show>
          </Field>
          <Show when={error()}>
            <FieldError>{error()}</FieldError>
          </Show>
          <Button type="submit" disabled={busy() || !ready()}>
            <Show when={busy()}>
              <Spinner />
            </Show>
            Save and continue
          </Button>
          <A href="/login" class={buttonVariants({ variant: 'link' })}>
            Sign in instead
          </A>
        </FieldGroup>
      </form>
    </AuthCard>
  );
}
