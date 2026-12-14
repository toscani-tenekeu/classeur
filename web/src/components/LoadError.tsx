import { TriangleAlertIcon } from 'lucide-solid';
import { Show } from 'solid-js';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';

export function LoadError(props: { message: string }) {
  return (
    <Show when={props.message}>
      <Alert variant="destructive">
        <TriangleAlertIcon />
        <AlertTitle>This could not be loaded</AlertTitle>
        <AlertDescription>{props.message}</AlertDescription>
      </Alert>
    </Show>
  );
}
