import { Show } from 'solid-js';
import { extension, KINDS, kindOf } from '@/lib/files';
import type { Entry } from '@/lib/types';
import { cn } from '@/lib/utils';

const LINES = ['text', 'code', 'doc', 'key', 'other'];

/** A file or folder icon in LitePanel's style: a page with a folded corner and a coloured band
 *  with the extension, or an amber folder. Links get a small arrow badge. */
export function FileIcon(props: { entry: Pick<Entry, 'name' | 'kind' | 'targetKind'>; size?: number; open?: boolean; class?: string }) {
  const kind = () => kindOf(props.entry);
  const folder = () => kind() === 'folder';
  const color = () => KINDS[kind()] ?? KINDS.other;
  const ext = () => {
    const value = extension(props.entry.name);
    return value && value.length <= 5 && !value.includes('.') ? value.toUpperCase() : value.split('.').at(-1)?.toUpperCase().slice(0, 4) ?? '';
  };
  const size = () => props.size ?? 20;
  const is = (value: string) => kind() === value;
  return (
    <svg class={cn('shrink-0', props.class)} width={size()} height={size()} viewBox="0 0 48 48" aria-hidden="true">
      <Show
        when={folder()}
        fallback={
          <>
            <path d="M11 4h18l10 10v28a2 2 0 0 1-2 2H11a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z" fill="var(--file-page)" stroke="var(--file-edge)" stroke-width="1.2" />
            <path d="M29 4v8a2 2 0 0 0 2 2h8" fill="var(--file-fold)" stroke="var(--file-edge)" stroke-width="1.2" stroke-linejoin="round" />
            <rect x="5" y="27" width="28" height="12" rx="2.5" fill={color()} />
            <Show when={ext() && size() >= 30}>
              <text x="19" y="35.8" text-anchor="middle" font-size="8" font-weight="700" fill="#fff" font-family="Archivo, system-ui, sans-serif" letter-spacing=".2">
                {ext().slice(0, 4)}
              </text>
            </Show>
            <g fill={color()} fill-opacity=".85">
              <Show when={LINES.includes(kind())}>
                <rect x="14" y="15" width="14" height="2" rx="1" />
                <rect x="14" y="20" width="18" height="2" rx="1" />
              </Show>
              <Show when={is('image')}>
                <path d="M14 24l5-6 4 4 3-3 6 5z" />
                <circle cx="27" cy="15.5" r="2" />
              </Show>
              <Show when={is('video')}>
                <path d="M19 13.5v10l8.5-5z" />
              </Show>
              <Show when={is('audio')}>
                <path d="M26 12v9.5a2.5 2.5 0 1 1-1.6-2.3V15l-5 1.2v7.3a2.5 2.5 0 1 1-1.6-2.3V13.8z" />
              </Show>
              <Show when={is('archive')}>
                <path d="M21 6h3v2h-3zm3 2h3v2h-3zm-3 2h3v2h-3zm3 2h3v2h-3zm-3 2h3v2h-3zm0 3h6v5h-6z" />
              </Show>
              <Show when={is('disk')}>
                <circle cx="23" cy="18" r="7" fill-opacity=".25" />
                <circle cx="23" cy="18" r="2.2" />
              </Show>
              <Show when={is('sheet')}>
                <path d="M14 13h18v11H14zm1.5 1.5v3h6v-3zm7.5 0v3h7.5v-3zm-7.5 4.5v3.5h6V19zm7.5 0v3.5h7.5V19z" />
              </Show>
              <Show when={is('slides')}>
                <path d="M14 13h18v11H14zm3 3v5h12v-5z" />
              </Show>
              <Show when={is('pdf')}>
                <path d="M15 14h14v2H15zm0 4h10v2H15zm0 4h12v2H15z" />
              </Show>
              <Show when={is('font')}>
                <path d="M17 24l5-12h2l5 12h-2.4l-1.2-3h-4.8l-1.2 3zm4.2-5h3.6L23 14.4z" />
              </Show>
              <Show when={is('exe')}>
                <path d="M16 13h14v11H16zm2 2v2h10v-2z" />
              </Show>
            </g>
          </>
        }
      >
        <path d="M4 12.5A3.5 3.5 0 0 1 7.5 9h11.2a3.5 3.5 0 0 1 2.6 1.15L24 13h16.5a3.5 3.5 0 0 1 3.5 3.5V19H4z" fill="#d99a1e" />
        <Show
          when={props.open}
          fallback={<path d="M4 17.5A3.5 3.5 0 0 1 7.5 14h33a3.5 3.5 0 0 1 3.5 3.5v20a3.5 3.5 0 0 1-3.5 3.5h-33A3.5 3.5 0 0 1 4 37.5z" fill="#f6b93b" />}
        >
          <path d="M8.2 19.4A3.5 3.5 0 0 1 11.6 17H43a2.5 2.5 0 0 1 2.4 3.2l-4.6 17.4A3.5 3.5 0 0 1 37.4 40H6.8A2.5 2.5 0 0 1 4.4 36.8z" fill="#f6b93b" />
        </Show>
        <path d="M4 22h40" stroke="#fff" stroke-opacity=".28" stroke-width="1.2" />
      </Show>
      <Show when={props.entry.kind === 'link'}>
        <g transform="translate(30 30)">
          <circle cx="7" cy="7" r="7" fill="var(--card)" />
          <path d="M4 10l6-6M6 4h4v4" stroke="var(--file-link)" stroke-width="1.6" fill="none" stroke-linecap="round" stroke-linejoin="round" />
        </g>
      </Show>
    </svg>
  );
}
