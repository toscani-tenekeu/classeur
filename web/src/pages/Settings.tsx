import { DownloadIcon, RefreshCwIcon, TriangleAlertIcon } from 'lucide-solid';
import { createSignal, For, Show } from 'solid-js';
import { GithubIcon } from '@/components/GithubIcon';
import { LoadError } from '@/components/LoadError';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Button, buttonVariants } from '@/components/ui/button';
import { Card, CardAction, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { Switch } from '@/components/ui/checkbox';
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Skeleton, Spinner } from '@/components/ui/misc';
import { toast } from '@/components/ui/sonner';
import { api, messageOf, post } from '@/lib/api';
import { ago } from '@/lib/format';
import { createApiResource } from '@/lib/resource';
import { setUpdateAvailable } from '@/lib/session';
import type { ActionResult, UpdateState } from '@/lib/types';

export default function Settings() {
  const { data: update, setData: setUpdate, error } = createApiResource<UpdateState>('/update');
  const [checking, setChecking] = createSignal(false);
  const [installing, setInstalling] = createSignal(false);
  const [restarting, setRestarting] = createSignal(false);

  async function check() {
    setChecking(true);
    try {
      const state = await post<UpdateState>('/update/check');
      setUpdate(state);
      setUpdateAvailable(state.available);
      if (state.error) toast.error(state.error);
      else if (!state.available) toast.success('You have the latest version.');
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    setChecking(false);
  }

  async function setAuto(enabled: boolean) {
    try {
      setUpdate(await post<UpdateState>('/update/auto', { enabled }));
    } catch (failure) {
      toast.error(messageOf(failure));
    }
  }

  async function waitForRestart() {
    setRestarting(true);
    await new Promise((resolve) => setTimeout(resolve, 3000));
    for (let attempt = 0; attempt < 60; attempt += 1) {
      try {
        await api('/session');
        window.location.reload();
        return;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 2000));
      }
    }
    setRestarting(false);
    toast.error('The panel did not come back. Check the service on the server.');
  }

  async function install() {
    setInstalling(true);
    try {
      const result = await post<ActionResult>('/update/apply');
      toast.success(result.message);
      await waitForRestart();
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    setInstalling(false);
  }

  const [current, setCurrent] = createSignal('');
  const [next, setNext] = createSignal('');
  const [repeat, setRepeat] = createSignal('');
  const [passwordError, setPasswordError] = createSignal('');
  const [saving, setSaving] = createSignal(false);
  const mismatch = () => repeat().length > 0 && repeat() !== next();
  const canSave = () => !!current() && next().length >= 10 && next() === repeat();

  async function changePassword(event: SubmitEvent) {
    event.preventDefault();
    setSaving(true);
    setPasswordError('');
    try {
      await post('/password', { current: current(), password: next() });
      setCurrent('');
      setNext('');
      setRepeat('');
      toast.success('Password changed. Other devices have been signed out.');
    } catch (failure) {
      setPasswordError(messageOf(failure));
    }
    setSaving(false);
  }

  return (
    <>
      <LoadError message={error()} />

      <Card>
        <CardHeader>
          <CardTitle>Updates</CardTitle>
          <CardAction>
            <a
              href="https://github.com/toscani-tenekeu/classeur"
              target="_blank"
              rel="noopener noreferrer"
              class={buttonVariants({ variant: 'ghost', size: 'icon' })}
              aria-label="Classeur on GitHub"
              title="Classeur on GitHub"
            >
              <GithubIcon />
            </a>
          </CardAction>
          <Show when={update()}>
            {(state) => (
              <CardDescription>
                Version {state().version}
                <Show when={state().commit}> ({state().commit})</Show>. Last checked {ago(state().checkedAt)}.
              </CardDescription>
            )}
          </Show>
        </CardHeader>
        <Show
          when={update()}
          fallback={
            <CardContent>
              <Skeleton class="h-20" />
            </CardContent>
          }
        >
          {(state) => (
            <CardContent class="flex flex-col gap-4">
              <Show
                when={state().managed}
                fallback={
                  <Alert>
                    <TriangleAlertIcon />
                    <AlertTitle>Updates are not available for this copy</AlertTitle>
                    <AlertDescription>Classeur updates itself from GitHub releases. Install it with the install script to get updates here.</AlertDescription>
                  </Alert>
                }
              >
                <Show
                  when={!restarting()}
                  fallback={
                    <Alert>
                      <Spinner />
                      <AlertTitle>Restarting</AlertTitle>
                      <AlertDescription>The new version is starting. This page reloads on its own.</AlertDescription>
                    </Alert>
                  }
                >
                  <Show when={state().available} fallback={<p class="text-muted-foreground text-sm">You have the latest version.</p>}>
                    <Alert>
                      <DownloadIcon />
                      <AlertTitle>Version {state().latestVersion} is available</AlertTitle>
                      <AlertDescription>
                        <ul>
                          <For each={state().commits.slice(0, 8)}>{(commit) => <li>{commit.subject}</li>}</For>
                          <Show when={state().commits.length > 8}>
                            <li>and {state().commits.length - 8} more</li>
                          </Show>
                        </ul>
                      </AlertDescription>
                    </Alert>
                  </Show>
                </Show>

                <Field orientation="horizontal">
                  <div class="flex flex-1 flex-col gap-1">
                    <FieldLabel>Install updates automatically</FieldLabel>
                    <FieldDescription>Classeur checks every six hours and installs new versions on its own.</FieldDescription>
                  </div>
                  <Switch checked={state().auto} onChange={setAuto} />
                </Field>
              </Show>
            </CardContent>
          )}
        </Show>
        <Show when={update()?.managed}>
          <CardFooter class="gap-2 border-t">
            <Show when={update()?.available}>
              <Button disabled={installing() || restarting()} onClick={install}>
                <Show when={installing()} fallback={<DownloadIcon data-icon="inline-start" />}>
                  <Spinner data-icon="inline-start" />
                </Show>
                {installing() ? 'Installing…' : 'Install update'}
              </Button>
            </Show>
            <Button variant="outline" disabled={checking() || installing() || restarting()} onClick={check}>
              <Show when={checking()} fallback={<RefreshCwIcon data-icon="inline-start" />}>
                <Spinner data-icon="inline-start" />
              </Show>
              Check for updates
            </Button>
          </CardFooter>
        </Show>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Password</CardTitle>
          <CardDescription>Changing it signs out every other device.</CardDescription>
        </CardHeader>
        <form onSubmit={changePassword}>
          <CardContent>
            <FieldGroup class="max-w-sm">
              <Field>
                <FieldLabel for="current">Current password</FieldLabel>
                <Input id="current" type="password" autocomplete="current-password" required value={current()} onValue={setCurrent} />
              </Field>
              <Field>
                <FieldLabel for="next">New password</FieldLabel>
                <Input id="next" type="password" autocomplete="new-password" required minLength={10} value={next()} onValue={setNext} />
                <FieldDescription>At least 10 characters.</FieldDescription>
              </Field>
              <Field data-invalid={mismatch() || undefined}>
                <FieldLabel for="repeat">Repeat new password</FieldLabel>
                <Input id="repeat" type="password" autocomplete="new-password" required value={repeat()} onValue={setRepeat} aria-invalid={mismatch()} />
                <Show when={mismatch()}>
                  <FieldError>The two passwords do not match.</FieldError>
                </Show>
              </Field>
              <Show when={passwordError()}>
                <FieldError>{passwordError()}</FieldError>
              </Show>
            </FieldGroup>
          </CardContent>
          <CardFooter class="mt-6 border-t">
            <Button type="submit" disabled={saving() || !canSave()}>
              <Show when={saving()}>
                <Spinner data-icon="inline-start" />
              </Show>
              Change password
            </Button>
          </CardFooter>
        </form>
      </Card>
    </>
  );
}
