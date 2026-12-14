import { For, Show } from 'solid-js';
import { LoadError } from '@/components/LoadError';
import { StatusBadge } from '@/components/StatusBadge';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import { Skeleton, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/misc';
import { bytes, dateTime } from '@/lib/format';
import { createApiResource } from '@/lib/resource';
import type { ActivityRow } from '@/lib/types';

export default function Activity() {
  const { data, error } = createApiResource<{ rows: ActivityRow[]; freed: number }>('/activity');

  return (
    <>
      <LoadError message={error()} />
      <Card>
        <CardHeader>
          <CardTitle>Activity</CardTitle>
          <CardDescription>
            Everything done from this panel, kept for 90 days.
            <Show when={data()?.freed}> {bytes(data()!.freed)} freed so far.</Show>
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Show
            when={data()}
            fallback={
              <div class="flex flex-col gap-2">
                <For each={Array(6)}>{() => <Skeleton class="h-9" />}</For>
              </div>
            }
          >
            {(result) => (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>When</TableHead>
                    <TableHead>Action</TableHead>
                    <TableHead>Target</TableHead>
                    <TableHead class="text-right">Freed</TableHead>
                    <TableHead class="text-right">Result</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  <For
                    each={result().rows}
                    fallback={
                      <TableRow>
                        <TableCell colSpan={5} class="text-muted-foreground py-10 text-center">
                          Nothing has been done yet.
                        </TableCell>
                      </TableRow>
                    }
                  >
                    {(row) => (
                      <TableRow>
                        <TableCell class="text-muted-foreground whitespace-nowrap">{dateTime(row.at)}</TableCell>
                        <TableCell class="font-medium">{row.action}</TableCell>
                        <TableCell class="max-w-80">
                          <p class="truncate">{row.target}</p>
                          <Show when={row.detail}>
                            <p class="text-muted-foreground truncate text-xs" title={row.detail}>
                              {row.detail}
                            </p>
                          </Show>
                        </TableCell>
                        <TableCell class="text-right tabular-nums">{row.freed ? bytes(row.freed) : ''}</TableCell>
                        <TableCell class="text-right">
                          <StatusBadge tone={row.ok ? 'good' : 'bad'}>{row.ok ? 'Done' : 'Failed'}</StatusBadge>
                        </TableCell>
                      </TableRow>
                    )}
                  </For>
                </TableBody>
              </Table>
            )}
          </Show>
        </CardContent>
      </Card>
    </>
  );
}
