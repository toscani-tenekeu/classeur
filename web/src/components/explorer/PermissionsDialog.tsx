import { createEffect, createSignal, For, on, Show } from 'solid-js';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Checkbox, Switch } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Select } from '@/components/ui/select';
import { toast } from '@/components/ui/sonner';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { api, messageOf, post } from '@/lib/api';
import { nameOf } from '@/lib/files';
import { track } from '@/lib/jobs';
import type { Account, Entry, Job } from '@/lib/types';

const ROLES = [
  { key: 0, label: 'Owner' },
  { key: 1, label: 'Group' },
  { key: 2, label: 'Others' },
];
const BITS = [
  { bit: 4, label: 'Read' },
  { bit: 2, label: 'Write' },
  { bit: 1, label: 'Run / open' },
];
const valid = (mode: string) => /^[0-7]{3,4}$/.test(mode);
const has = (mode: string, role: number, bit: number) => ((Number(mode.slice(-3)[role]) || 0) & bit) !== 0;

let accountsCache: { users: Account[]; groups: Account[] } | null = null;

export function PermissionsDialog(props: { open: boolean; onOpenChange: (open: boolean) => void; entries: Entry[] }) {
  const [tab, setTab] = createSignal('permissions');
  const [fileMode, setFileMode] = createSignal('644');
  const [folderMode, setFolderMode] = createSignal('755');
  const [recursive, setRecursive] = createSignal(false);
  const [user, setUser] = createSignal('');
  const [group, setGroup] = createSignal('');
  const [accounts, setAccounts] = createSignal(accountsCache);
  const [busy, setBusy] = createSignal(false);

  const hasFolders = () => props.entries.some((entry) => entry.kind === 'directory');
  const hasFiles = () => props.entries.some((entry) => entry.kind !== 'directory');
  const title = () => (props.entries.length === 1 ? props.entries[0]!.name : `${props.entries.length} items`);

  createEffect(
    on(
      () => props.open,
      async (open) => {
        if (!open) return;
        const first = props.entries[0];
        const fileEntry = props.entries.find((entry) => entry.kind !== 'directory');
        const folderEntry = props.entries.find((entry) => entry.kind === 'directory');
        setFileMode(fileEntry ? fileEntry.mode.slice(-3) : '644');
        setFolderMode(folderEntry ? folderEntry.mode.slice(-3) : '755');
        setRecursive(false);
        setUser(first?.owner ?? '');
        setGroup(first?.group ?? '');
        setTab('permissions');
        if (!accountsCache) {
          accountsCache = await api<{ users: Account[]; groups: Account[] }>('/accounts').catch(() => null);
          setAccounts(accountsCache);
        }
      },
    ),
  );

  const modeOf = (which: 'file' | 'folder') => (which === 'file' ? fileMode() : folderMode());
  const setModeOf = (which: 'file' | 'folder', value: string) => (which === 'file' ? setFileMode(value) : setFolderMode(value));

  function toggle(which: 'file' | 'folder', role: number, bit: number, on: boolean) {
    const digits = modeOf(which).slice(-3).padStart(3, '0').split('').map(Number);
    digits[role] = on ? digits[role]! | bit : digits[role]! & ~bit;
    setModeOf(which, digits.join(''));
  }

  const worldWritable = () => (hasFiles() && has(fileMode(), 2, 2)) || (hasFolders() && has(folderMode(), 2, 2));
  const noOwnerAccess = () => (hasFiles() && !has(fileMode(), 0, 4)) || (hasFolders() && !has(folderMode(), 0, 1));

  async function apply() {
    setBusy(true);
    try {
      const paths = props.entries.map((entry) => entry.path);
      const body =
        tab() === 'permissions'
          ? {
              paths,
              fileMode: hasFiles() || recursive() ? fileMode() : null,
              folderMode: hasFolders() ? folderMode() : null,
              recursive: recursive(),
            }
          : { paths, user: user(), group: group(), recursive: recursive() };
      track(await post<Job>('/fs/permissions', body));
      props.onOpenChange(false);
    } catch (failure) {
      toast.error(messageOf(failure));
    }
    setBusy(false);
  }

  const accountOptions = (list: Account[] | undefined) => (list ?? []).map((account) => ({ value: account.name, label: `${account.name} (${account.id})` }));

  return (
    <Dialog open={props.open} onOpenChange={props.onOpenChange}>
      <DialogContent class="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>Permissions of {title()}</DialogTitle>
          <DialogDescription>Who may read, change and run {props.entries.length === 1 ? 'it' : 'them'}.</DialogDescription>
        </DialogHeader>

        <Tabs value={tab()} onChange={setTab}>
          <TabsList>
            <TabsTrigger value="permissions">Permissions</TabsTrigger>
            <TabsTrigger value="owner">Owner</TabsTrigger>
          </TabsList>
        </Tabs>

        <Show when={tab() === 'permissions'}>
          <div class="flex flex-col gap-4">
            <For each={['file', 'folder'] as const}>
              {(which) => (
                <Show when={which === 'file' ? hasFiles() || recursive() : hasFolders()}>
                  <div class="flex flex-col gap-2">
                    <div class="flex items-center justify-between gap-2">
                      <p class="text-sm font-medium">{which === 'file' ? 'Files' : 'Folders'}</p>
                      <Input
                        value={modeOf(which)}
                        onValue={(value) => setModeOf(which, value)}
                        class="h-8 w-20 text-center font-mono"
                        maxLength={4}
                        aria-label={`${which === 'file' ? 'Files' : 'Folders'} as a number`}
                        aria-invalid={!valid(modeOf(which))}
                      />
                    </div>
                    <div class="bg-muted/50 grid grid-cols-4 items-center gap-y-2 rounded-md p-3 text-sm">
                      <span />
                      <For each={BITS}>{(bit) => <span class="text-muted-foreground text-center text-xs">{bit.label}</span>}</For>
                      <For each={ROLES}>
                        {(role) => (
                          <>
                            <span>{role.label}</span>
                            <For each={BITS}>
                              {(bit) => (
                                <span class="flex justify-center">
                                  <Checkbox
                                    checked={has(modeOf(which), role.key, bit.bit)}
                                    aria-label={`${role.label} ${bit.label}`}
                                    onChange={(on) => toggle(which, role.key, bit.bit, on)}
                                  />
                                </span>
                              )}
                            </For>
                          </>
                        )}
                      </For>
                    </div>
                  </div>
                </Show>
              )}
            </For>
            <Show
              when={worldWritable()}
              fallback={
                <Show when={noOwnerAccess()}>
                  <Alert>
                    <AlertDescription>The owner will not be able to read {hasFolders() ? 'or open' : ''} them any more.</AlertDescription>
                  </Alert>
                </Show>
              }
            >
              <Alert variant="destructive">
                <AlertDescription>Anyone on this server will be able to change these. That is rarely a good idea.</AlertDescription>
              </Alert>
            </Show>
          </div>
        </Show>

        <Show when={tab() === 'owner'}>
          <FieldGroup>
            <Field>
              <FieldLabel>User</FieldLabel>
              <Select value={user()} onChange={setUser} options={accountOptions(accounts()?.users)} aria-label="User" />
            </Field>
            <Field>
              <FieldLabel>Group</FieldLabel>
              <Select value={group()} onChange={setGroup} options={accountOptions(accounts()?.groups)} aria-label="Group" />
              <Show when={!accounts()}>
                <FieldError>The list of users could not be loaded.</FieldError>
              </Show>
            </Field>
          </FieldGroup>
        </Show>

        <Show when={hasFolders()}>
          <Field orientation="horizontal">
            <div class="flex flex-1 flex-col gap-1">
              <FieldLabel>Also change everything inside</FieldLabel>
              <FieldDescription>
                Applies to every file and folder in {props.entries.length === 1 ? nameOf(props.entries[0]!.path) : 'the selected folders'}.
              </FieldDescription>
            </div>
            <Switch checked={recursive()} onChange={setRecursive} />
          </Field>
        </Show>

        <DialogFooter>
          <Button variant="outline" onClick={() => props.onOpenChange(false)}>
            Cancel
          </Button>
          <Button disabled={busy() || (tab() === 'permissions' ? !valid(fileMode()) || !valid(folderMode()) : !user() || !group())} onClick={apply}>
            Apply
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
