import { useNavigate } from '@solidjs/router';
import { createSignal, Show } from 'solid-js';
import { AuthCard } from '@/components/AuthCard';
import { Button } from '@/components/ui/button';
import { Field, FieldError, FieldGroup, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Spinner } from '@/components/ui/misc';
import { messageOf, post } from '@/lib/api';
import { setSignedIn } from '@/lib/session';

export default function Login() {
  const navigate = useNavigate();
  const [password, setPassword] = createSignal('');
  const [error, setError] = createSignal('');
  const [busy, setBusy] = createSignal(false);

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    setBusy(true);
    setError('');
    try {
      await post('/login', { password: password() });
      setSignedIn(true);
      navigate('/');
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <AuthCard title="Sign in" description="Enter the admin password for this server.">
      <form onSubmit={submit}>
        <FieldGroup>
          <Field data-invalid={!!error() || undefined}>
            <FieldLabel for="password">Password</FieldLabel>
            <Input
              id="password"
              type="password"
              autocomplete="current-password"
              autofocus
              required
              value={password()}
              onValue={setPassword}
              aria-invalid={!!error()}
            />
            <Show when={error()}>
              <FieldError>{error()}</FieldError>
            </Show>
          </Field>
          <Button type="submit" disabled={busy() || !password()}>
            <Show when={busy()}>
              <Spinner />
            </Show>
            Sign in
          </Button>
        </FieldGroup>
      </form>
    </AuthCard>
  );
}
