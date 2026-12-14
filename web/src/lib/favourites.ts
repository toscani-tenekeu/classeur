import { createSignal } from 'solid-js';
import { toast } from '@/components/ui/sonner';
import { api, messageOf } from './api';

export const [favourites, setFavourites] = createSignal<string[]>([]);

export async function loadFavourites() {
  setFavourites(await api<string[]>('/favourites').catch(() => favourites()));
}

async function save(paths: string[]) {
  try {
    setFavourites(await api<string[]>('/favourites', { method: 'PUT', body: { paths } }));
  } catch (failure) {
    toast.error(messageOf(failure));
  }
}

export const addFavourite = (path: string) => save([...favourites().filter((item) => item !== path), path]);
export const removeFavourite = (path: string) => save(favourites().filter((item) => item !== path));
