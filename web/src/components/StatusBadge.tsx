import type { JSX } from 'solid-js';
import { Badge } from '@/components/ui/badge';

export type Tone = 'good' | 'bad' | 'warn' | 'idle';

export function StatusBadge(props: { tone: Tone; class?: string; children: JSX.Element }) {
  return (
    <Badge variant={props.tone === 'bad' ? 'destructive' : props.tone === 'good' ? 'secondary' : 'outline'} class={props.class}>
      {props.children}
    </Badge>
  );
}
