import { createSignal } from 'solid-js';

/** Items copied or cut in one folder, waiting to be pasted in another. */
export const [clipboard, setClipboardValue] = createSignal<{ op: 'copy' | 'move'; paths: string[] } | null>(null);

export function setClipboard(op: 'copy' | 'move', paths: string[]) {
  setClipboardValue(paths.length ? { op, paths: [...paths] } : null);
}
