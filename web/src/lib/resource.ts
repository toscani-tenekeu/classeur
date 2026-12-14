import { createEffect, createSignal, on, onCleanup } from 'solid-js';
import { api, messageOf } from './api';

/** Loads an API resource while the component lives; `path` may be a function, and a new path reloads it. */
export function createApiResource<T>(path: string | (() => string)) {
  const [data, setData] = createSignal<T | null>(null);
  const [error, setError] = createSignal('');
  let request = 0;
  const url = () => (typeof path === 'function' ? path() : path);

  async function refresh() {
    const current = ++request;
    try {
      const result = await api<T>(url());
      if (current !== request) return;
      setData(() => result);
      setError('');
    } catch (failure) {
      if (current === request) setError(messageOf(failure));
    }
  }

  createEffect(on(url, () => void refresh()));
  onCleanup(() => request++);
  return { data, setData, error, refresh };
}

/** A value kept in localStorage, so a view choice survives a reload. */
export function createStored<T>(key: string, initial: T) {
  let start = initial;
  try {
    const saved = localStorage.getItem(key);
    // Strings are kept as they are (as Classeur 0.x did), other values as JSON.
    if (saved !== null) start = (typeof initial === 'string' ? saved : JSON.parse(saved)) as T;
  } catch {
    // Private mode or an unreadable value: use the default.
  }
  const [value, setValue] = createSignal<T>(start);
  const set = (next: T) => {
    setValue(() => next);
    try {
      localStorage.setItem(key, typeof next === 'string' ? next : JSON.stringify(next));
    } catch {
      // Not saved; the choice still applies until the page is closed.
    }
  };
  return [value, set] as const;
}

/** The current time, updated every second while the component is shown. */
export function createNow() {
  const [now, setNow] = createSignal(Date.now());
  const timer = setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(timer));
  return now;
}
