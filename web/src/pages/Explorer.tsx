import { useNavigate, useSearchParams } from '@solidjs/router';
import {
  ArrowDownIcon, ArrowLeftIcon, ArrowRightIcon, ArrowUpIcon, ChevronRightIcon, ClipboardPasteIcon, CopyIcon, DownloadIcon, EllipsisIcon,
  FilePlusIcon, FolderPlusIcon, GlobeIcon, LayoutGridIcon, ListIcon, LockIcon, PencilLineIcon, PlusIcon, RefreshCwIcon, ScissorsIcon,
  SearchIcon, StarIcon, Trash2Icon, UploadIcon, XIcon,
} from 'lucide-solid';
import { batch, createEffect, createMemo, createSignal, For, type JSX, Match, on, onCleanup, onMount, Show, Switch } from 'solid-js';
import { ArchiveDialog } from '@/components/explorer/ArchiveDialog';
import { CompressDialog } from '@/components/explorer/CompressDialog';
import { DeleteDialog } from '@/components/explorer/DeleteDialog';
import { DetailsSheet } from '@/components/explorer/DetailsSheet';
import { FetchDialog } from '@/components/explorer/FetchDialog';
import { NameDialog } from '@/components/explorer/NameDialog';
import { PermissionsDialog } from '@/components/explorer/PermissionsDialog';
import { PreviewDialog } from '@/components/explorer/PreviewDialog';
import { TransferDialog } from '@/components/explorer/TransferDialog';
import { FileIcon } from '@/components/FileIcon';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuShortcut, ContextMenuTrigger } from '@/components/ui/context-menu';
import {
  DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Field, FieldLabel } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import {
  ButtonGroup, Empty, EmptyDescription, EmptyHeader, EmptyTitle, Skeleton, Spinner, Table, TableBody, TableCell, TableHead, TableHeader, TableRow,
} from '@/components/ui/misc';
import { Select } from '@/components/ui/select';
import { toast } from '@/components/ui/sonner';
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group';
import { TooltipContent, TooltipRoot, TooltipTrigger } from '@/components/ui/tooltip';
import { api, messageOf, post } from '@/lib/api';
import { clipboard, setClipboard, setClipboardValue } from '@/lib/clipboard';
import { addFavourite, favourites, removeFavourite } from '@/lib/favourites';
import { downloadUrl, nameOf, type Opener, openerFor, parentOf, rawUrl, symbolic, zipUrl } from '@/lib/files';
import { bytes, dateTime } from '@/lib/format';
import { onJobFinished } from '@/lib/jobs';
import { createStored } from '@/lib/resource';
import type { Entry, Listing, Search, SearchResult } from '@/lib/types';
import { type Conflict, enqueue, filesFromDrop } from '@/lib/uploads';
import { cn } from '@/lib/utils';

type SortKey = 'name' | 'size' | 'modified' | 'mode' | 'owner';
type NameRequest = {
  title: string;
  description: string;
  label: string;
  initial: string;
  confirm: string;
  selectStem?: boolean;
  submit: (name: string) => Promise<void>;
};

const DRAG_TYPE = 'application/x-classeur-paths';
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
const isFolder = (entry: Entry) => entry.kind === 'directory' || (entry.kind === 'link' && entry.targetKind === 'directory');
const thumbnail = (entry: Entry) => openerFor(entry) === 'image' && entry.size < 15 * 1024 * 1024;
const carries = (event: DragEvent, type: string) => [...(event.dataTransfer?.types ?? [])].includes(type);

const SORT_COLUMNS: { key: SortKey; label: string; class: string }[] = [
  { key: 'size', label: 'Size', class: 'w-24 text-right' },
  { key: 'modified', label: 'Modified', class: 'w-40' },
  { key: 'mode', label: 'Permissions', class: 'w-32' },
  { key: 'owner', label: 'Owner', class: 'w-32' },
];
const SIZES = [
  { value: '0', label: 'Any size' },
  { value: '1', label: '1 MB or more' },
  { value: '100', label: '100 MB or more' },
  { value: '1024', label: '1 GB or more' },
  { value: 'custom', label: 'Your own…' },
];
const AGES = [
  { value: '0', label: 'Any time' },
  { value: '1', label: 'Today' },
  { value: '7', label: 'In the last 7 days' },
  { value: '30', label: 'In the last 30 days' },
  { value: '-90', label: 'More than 90 days ago' },
  { value: '-365', label: 'More than a year ago' },
  { value: 'custom', label: 'Your own…' },
];
const AGE_WAYS = [
  { value: 'older', label: 'More than' },
  { value: 'newer', label: 'Within the last' },
];
const KINDS = [
  { value: 'any', label: 'Anything' },
  { value: 'file', label: 'Files' },
  { value: 'directory', label: 'Folders' },
];

/** A toolbar button with a tooltip that names it and its shortcut. */
function ToolButton(props: { label: string; shortcut?: string; disabled?: boolean; onClick: () => void; children: JSX.Element }) {
  return (
    <TooltipRoot>
      <TooltipTrigger
        as={(p: Record<string, unknown>) => (
          <Button {...p} variant="outline" size="icon" aria-label={props.label} disabled={props.disabled} onClick={props.onClick}>
            {props.children}
          </Button>
        )}
      />
      <TooltipContent>
        {props.label}
        <Show when={props.shortcut}>
          <span class="opacity-60">{props.shortcut}</span>
        </Show>
      </TooltipContent>
    </TooltipRoot>
  );
}

export default function Explorer() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const path = createMemo(() => {
    const value = params.path;
    return typeof value === 'string' && value.startsWith('/') ? value : '/';
  });
  const edit = (target: string) => navigate(`/edit?path=${encodeURIComponent(target)}`);
  const go = (target: string) => {
    if (target !== path()) navigate(`/files?path=${encodeURIComponent(target)}`);
  };

  // ---- Listing ------------------------------------------------------------------------

  const [listing, setListing] = createSignal<Listing | null>(null);
  const [error, setError] = createSignal('');
  const [loading, setLoading] = createSignal(false);
  const [selected, setSelected] = createSignal(new Set<string>());
  let request = 0;

  async function load(keepSelection = false) {
    const current = ++request;
    setLoading(true);
    try {
      const result = await api<Listing>(`/fs/list?path=${encodeURIComponent(path())}`);
      if (current !== request) return;
      batch(() => {
        setListing(result);
        setError('');
        if (!keepSelection) setSelected(new Set<string>());
        else setSelected(new Set([...selected()].filter((item) => result.entries.some((entry) => entry.path === item))));
      });
    } catch (failure) {
      if (current === request) {
        setError(messageOf(failure));
        setListing(null);
      }
    } finally {
      if (current === request) setLoading(false);
    }
  }

  const stopListening = onJobFinished((folders) => {
    if (folders.includes(path())) void load(true);
  });

  // ---- View options -------------------------------------------------------------------

  const [view, setView] = createStored<'list' | 'grid'>('classeur.view', 'list');
  const [showHidden, setShowHidden] = createStored('classeur.hidden', false);
  const [sortKey, setSortKey] = createStored<SortKey>('classeur.sort', 'name');
  const [sortDesc, setSortDesc] = createStored('classeur.sortDesc', false);
  const [filter, setFilter] = createSignal('');

  const visible = createMemo(() => {
    const term = filter().trim().toLowerCase();
    const list = (listing()?.entries ?? []).filter((entry) => (showHidden() || !entry.hidden) && (!term || entry.name.toLowerCase().includes(term)));
    const direction = sortDesc() ? -1 : 1;
    const key = sortKey();
    return list.sort((a, b) => {
      if (isFolder(a) !== isFolder(b)) return isFolder(a) ? -1 : 1;
      let order = 0;
      if (key === 'size') order = a.size - b.size;
      else if (key === 'modified') order = a.modified - b.modified;
      else if (key === 'mode') order = a.mode.localeCompare(b.mode);
      else if (key === 'owner') order = a.owner.localeCompare(b.owner);
      return (order || collator.compare(a.name, b.name)) * direction;
    });
  });

  const hiddenCount = createMemo(() => (showHidden() ? 0 : (listing()?.entries ?? []).filter((entry) => entry.hidden).length));

  function sortBy(key: SortKey) {
    if (sortKey() === key) setSortDesc(!sortDesc());
    else {
      setSortKey(key);
      setSortDesc(key === 'size' || key === 'modified');
    }
  }

  const allCrumbs = createMemo(() => {
    const parts = path().split('/').filter(Boolean);
    return parts.map((name, index) => ({ name, path: `/${parts.slice(0, index + 1).join('/')}` }));
  });
  /** Deep paths keep the first folder and the last three; the middle folds into “…”. */
  const crumbs = createMemo(() => (allCrumbs().length > 5 ? [allCrumbs()[0]!, null, ...allCrumbs().slice(-3)] : allCrumbs()));
  const [editingPath, setEditingPath] = createSignal(false);
  const [typedPath, setTypedPath] = createSignal('');

  function startEditingPath() {
    setTypedPath(path());
    setEditingPath(true);
    setTimeout(() => (document.getElementById('path-input') as HTMLInputElement | null)?.select(), 0);
  }

  function submitPath(event: SubmitEvent) {
    event.preventDefault();
    const value = typedPath().trim();
    setEditingPath(false);
    if (value.startsWith('/')) go(value.length > 1 ? value.replace(/\/+$/, '') : '/');
  }

  const isFavourite = () => favourites().includes(path());
  const readOnly = () => !listing()?.writable;

  // ---- Selection ------------------------------------------------------------------------

  let anchor = -1;
  const selectedEntries = createMemo(() => visible().filter((entry) => selected().has(entry.path)));
  const selectedSize = () => selectedEntries().reduce((sum, entry) => sum + entry.size, 0);
  const allSelected = () => visible().length > 0 && selectedEntries().length === visible().length;
  const clearSelection = () => setSelected(new Set<string>());
  const selectAll = () => setSelected(new Set(visible().map((entry) => entry.path)));

  function select(entry: Entry, event?: MouseEvent | KeyboardEvent) {
    const index = visible().indexOf(entry);
    const additive = !!event && (event.ctrlKey || event.metaKey);
    const next = new Set(additive ? selected() : []);
    if (event?.shiftKey && anchor >= 0) {
      const [from, to] = [Math.min(anchor, index), Math.max(anchor, index)];
      for (const item of visible().slice(from, to + 1)) next.add(item.path);
    } else if (additive && selected().has(entry.path)) {
      next.delete(entry.path);
      anchor = index;
    } else {
      next.add(entry.path);
      anchor = index;
    }
    setSelected(next);
  }

  function toggleOne(entry: Entry, on: boolean) {
    const next = new Set(selected());
    if (on) next.add(entry.path);
    else next.delete(entry.path);
    setSelected(next);
    anchor = visible().indexOf(entry);
  }

  // ---- Opening --------------------------------------------------------------------------

  const [preview, setPreview] = createSignal<{ entry: Entry; opener: Opener } | null>(null);
  const [previewOpen, setPreviewOpen] = createSignal(false);
  const [archivePath, setArchivePath] = createSignal<string | null>(null);
  const [archiveOpen, setArchiveOpen] = createSignal(false);
  const [detailsPath, setDetailsPath] = createSignal<string | null>(null);
  const [detailsOpen, setDetailsOpen] = createSignal(false);

  function openEntry(entry: Entry) {
    const opener = openerFor(entry);
    if (opener === 'folder') return go(entry.path);
    if (opener === 'text') return edit(entry.path);
    if (opener === 'archive') {
      setArchivePath(entry.path);
      setArchiveOpen(true);
      return;
    }
    if (opener === 'other') return showDetails(entry.path);
    setPreview({ entry, opener });
    setPreviewOpen(true);
  }

  function previewAsText(entry: Entry) {
    setPreview({ entry, opener: 'text' });
    setPreviewOpen(true);
  }

  function showDetails(target: string) {
    setDetailsPath(target);
    setDetailsOpen(true);
  }

  function download(entries: Entry[]) {
    const link = document.createElement('a');
    link.href = entries.length === 1 && entries[0]!.kind === 'file' ? downloadUrl(entries[0]!.path) : zipUrl(entries.map((entry) => entry.path));
    link.download = '';
    document.body.append(link);
    link.click();
    link.remove();
  }

  async function copyPath(entries: Entry[]) {
    try {
      await navigator.clipboard.writeText(entries.map((entry) => entry.path).join('\n'));
      toast.success(entries.length === 1 ? 'Path copied.' : 'Paths copied.');
    } catch {
      toast.error('The browser did not allow copying.');
    }
  }

  // ---- Changing ---------------------------------------------------------------------------

  const [nameRequest, setNameRequest] = createSignal<NameRequest | null>(null);
  const [nameOpen, setNameOpen] = createSignal(false);

  function askName(options: NameRequest) {
    setNameRequest(options);
    setNameOpen(true);
  }

  function newFolder() {
    askName({
      title: 'New folder',
      description: `In ${path()}`,
      label: 'Name',
      initial: 'New folder',
      confirm: 'Create',
      submit: async (name) => {
        await post('/fs/folder', { parent: path(), name });
        await load();
      },
    });
  }

  function newFile() {
    askName({
      title: 'New file',
      description: `An empty file in ${path()}. It opens in the editor.`,
      label: 'Name',
      initial: 'new-file.txt',
      confirm: 'Create',
      selectStem: true,
      submit: async (name) => {
        const created = await post<{ path: string }>('/fs/file', { parent: path(), name });
        edit(created.path);
      },
    });
  }

  function renameEntry(entry: Entry) {
    askName({
      title: `Rename ${entry.name}`,
      description: 'Programs or links that use the old name will no longer find it.',
      label: 'New name',
      initial: entry.name,
      confirm: 'Rename',
      selectStem: entry.kind !== 'directory',
      submit: async (name) => {
        await post('/fs/rename', { path: entry.path, name });
        await load();
      },
    });
  }

  function linkEntry(entry: Entry) {
    askName({
      title: `Create a link to ${entry.name}`,
      description: `A shortcut in ${path()} that points to ${entry.path}. Removing the link later leaves the original alone.`,
      label: 'Link name',
      initial: `${entry.name} link`,
      confirm: 'Create link',
      submit: async (name) => {
        await post('/fs/link', { target: entry.path, parent: path(), name });
        await load(true);
      },
    });
  }

  const [transfer, setTransfer] = createSignal<{ op: 'copy' | 'move'; paths: string[]; destination: string } | null>(null);
  const [transferOpen, setTransferOpen] = createSignal(false);

  function askTransfer(op: 'copy' | 'move', paths: string[], destination: string) {
    if (!paths.length) return;
    if (op === 'move' && paths.every((item) => parentOf(item) === destination)) return;
    setTransfer({ op, paths, destination });
    setTransferOpen(true);
  }

  function paste(destination = path()) {
    const held = clipboard();
    if (held) askTransfer(held.op, held.paths, destination);
  }

  function afterTransfer() {
    if (transfer()?.op === 'move' && clipboard()?.op === 'move') setClipboardValue(null);
  }

  const itemsLabel = (entries: Entry[]) => (entries.length === 1 ? entries[0]!.name : `${entries.length} items`);

  function cut(entries: Entry[]) {
    setClipboard(
      'move',
      entries.map((entry) => entry.path),
    );
    toast(`${itemsLabel(entries)} ready to move. Open the destination and paste.`);
  }

  function copy(entries: Entry[]) {
    setClipboard(
      'copy',
      entries.map((entry) => entry.path),
    );
    toast(`${itemsLabel(entries)} ready to copy. Open the destination and paste.`);
  }

  const [deletePaths, setDeletePaths] = createSignal<string[]>([]);
  const [deleteOpen, setDeleteOpen] = createSignal(false);
  function askDelete(entries: Entry[]) {
    if (!entries.length) return;
    setDeletePaths(entries.map((entry) => entry.path));
    setDeleteOpen(true);
  }

  const [permissionEntries, setPermissionEntries] = createSignal<Entry[]>([]);
  const [permissionsOpen, setPermissionsOpen] = createSignal(false);
  function askPermissions(entries: Entry[]) {
    setPermissionEntries(entries);
    setPermissionsOpen(true);
  }

  const [compressPaths, setCompressPaths] = createSignal<string[]>([]);
  const [compressOpen, setCompressOpen] = createSignal(false);
  function askCompress(entries: Entry[]) {
    setCompressPaths(entries.map((entry) => entry.path));
    setCompressOpen(true);
  }

  const [fetchOpen, setFetchOpen] = createSignal(false);

  // ---- Uploads -------------------------------------------------------------------------------

  let fileInput!: HTMLInputElement;
  let folderInput!: HTMLInputElement;
  const [uploadConflict, setUploadConflict] = createSignal<Conflict>('rename');

  function startUpload(dir: string, files: { file: File; relative: string }[]) {
    if (!files.length) return;
    enqueue(dir, files, uploadConflict(), (done) => {
      if (done === path() || parentOf(done) === path()) void load(true);
    });
    toast(`Uploading ${files.length === 1 ? files[0]!.relative : `${files.length} files`}…`);
  }

  function pickedFiles(event: Event, keepFolders: boolean) {
    const input = event.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])].map((file) => ({
      file,
      relative: keepFolders && file.webkitRelativePath ? file.webkitRelativePath : file.name,
    }));
    input.value = '';
    startUpload(path(), files);
  }

  // ---- Drag and drop -----------------------------------------------------------------------

  const [dropTarget, setDropTarget] = createSignal<string | null>(null);
  const [draggingFiles, setDraggingFiles] = createSignal(false);

  function dragStart(entry: Entry, event: DragEvent) {
    if (!selected().has(entry.path)) select(entry);
    const paths = selectedEntries().map((item) => item.path);
    event.dataTransfer?.setData(DRAG_TYPE, JSON.stringify(paths));
    event.dataTransfer?.setData('text/plain', paths.join('\n'));
    if (event.dataTransfer) event.dataTransfer.effectAllowed = 'copyMove';
  }

  function dragOverFolder(entry: Entry, event: DragEvent) {
    if (!isFolder(entry) || (!carries(event, DRAG_TYPE) && !carries(event, 'Files'))) return;
    if (carries(event, DRAG_TYPE) && selected().has(entry.path)) return;
    event.preventDefault();
    event.stopPropagation();
    setDropTarget(entry.path);
    if (event.dataTransfer) event.dataTransfer.dropEffect = event.ctrlKey || event.altKey ? 'copy' : 'move';
  }

  function dragLeaveFolder(entry: Entry) {
    if (dropTarget() === entry.path) setDropTarget(null);
  }

  async function dropOnFolder(entry: Entry, event: DragEvent) {
    setDropTarget(null);
    setDraggingFiles(false);
    if (!isFolder(entry)) return;
    event.preventDefault();
    event.stopPropagation();
    const internal = event.dataTransfer?.getData(DRAG_TYPE);
    if (internal) {
      const paths = (JSON.parse(internal) as string[]).filter((item) => item !== entry.path);
      askTransfer(event.ctrlKey || event.altKey ? 'copy' : 'move', paths, entry.path);
    } else if (event.dataTransfer) {
      startUpload(entry.path, await filesFromDrop(event.dataTransfer));
    }
  }

  function dragOverArea(event: DragEvent) {
    if (!carries(event, 'Files') || readOnly()) return;
    event.preventDefault();
    setDraggingFiles(true);
  }

  async function dropOnArea(event: DragEvent) {
    setDraggingFiles(false);
    if (!carries(event, 'Files') || !event.dataTransfer || readOnly()) return;
    event.preventDefault();
    startUpload(path(), await filesFromDrop(event.dataTransfer));
  }

  // ---- Context menu ---------------------------------------------------------------------------

  const [menuEntries, setMenuEntries] = createSignal<Entry[]>([]);

  function onContextMenu(event: MouseEvent) {
    const row = (event.target as HTMLElement).closest<HTMLElement>('[data-path]');
    const entry = row ? visible().find((item) => item.path === row.dataset.path) : undefined;
    if (!entry) {
      clearSelection();
      setMenuEntries([]);
      return;
    }
    if (!selected().has(entry.path)) select(entry);
    setMenuEntries(selectedEntries());
  }

  const single = () => (menuEntries().length === 1 ? menuEntries()[0]! : null);

  // ---- Search ----------------------------------------------------------------------------------

  const [searchOpen, setSearchOpen] = createSignal(false);
  const [searching, setSearching] = createSignal(false);
  const [results, setResults] = createSignal<Search | null>(null);
  const [query, setQuery] = createSignal({ text: '', ext: '', size: '0', customSize: '', age: '0', customAge: '', ageWay: 'older', kind: 'any' });
  const setField = (key: keyof ReturnType<typeof query>) => (value: string) => {
    setQuery({ ...query(), [key]: value });
  };
  let searchAbort: AbortController | null = null;

  /** Minimum size in bytes, from the list or from your own number of MB. */
  function minimumBytes(): number {
    if (query().size !== 'custom') return Number(query().size) * 1024 * 1024;
    const value = Number(String(query().customSize).replace(',', '.'));
    return Number.isFinite(value) && value > 0 ? Math.round(value * 1024 * 1024) : 0;
  }

  async function runSearch(event?: SubmitEvent) {
    event?.preventDefault();
    searchAbort?.abort();
    const abort = new AbortController();
    searchAbort = abort;
    setSearching(true);
    const current = query();
    let [days, older] = current.age.startsWith('-') ? [current.age.slice(1), '1'] : [current.age, '0'];
    if (current.age === 'custom') {
      days = String(Math.max(0, Math.floor(Number(current.customAge) || 0)));
      older = current.ageWay === 'older' ? '1' : '0';
    }
    const search = new URLSearchParams({
      path: path(),
      q: current.text,
      ext: current.ext,
      min: String(minimumBytes()),
      days: days!,
      older: older!,
      kind: current.kind,
    });
    try {
      setResults(await api<Search>(`/fs/search?${search}`, { signal: abort.signal }));
    } catch (failure) {
      if (!abort.signal.aborted) toast.error(messageOf(failure));
    }
    if (searchAbort === abort) setSearching(false);
  }

  /** Stops the search; the server stops walking folders as soon as the request is gone. */
  function stopSearch() {
    searchAbort?.abort();
    searchAbort = null;
    setSearching(false);
  }

  function closeSearch() {
    stopSearch();
    setSearchOpen(false);
    setResults(null);
  }

  function openResult(result: SearchResult) {
    const entry = { ...result, target: null, targetKind: null, mode: '', group: '', hidden: false } as Entry;
    if (result.kind === 'directory') go(result.path);
    else openEntry(entry);
  }

  /** A path to select once its folder has loaded, after “Show in folder”. */
  const [reveal, setReveal] = createSignal<string | null>(null);
  createEffect(() => {
    const target = reveal();
    if (target && listing()?.path === parentOf(target)) {
      setSelected(new Set([target]));
      setReveal(null);
    }
  });

  function revealResult(result: SearchResult) {
    closeSearch();
    setReveal(result.path);
    go(parentOf(result.path));
  }

  createEffect(
    on(path, () => {
      setFilter('');
      setSearchOpen(false);
      setResults(null);
      void load();
    }),
  );

  // ---- Keyboard -------------------------------------------------------------------------------

  function onKey(event: KeyboardEvent) {
    const target = event.target as HTMLElement;
    if (target.closest('input, textarea, select, [contenteditable="true"]')) return;
    if (document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')) return;
    const mod = event.ctrlKey || event.metaKey;
    const chosen = selectedEntries();
    const key = event.key.toLowerCase();

    if (mod && key === 'a') {
      event.preventDefault();
      selectAll();
    } else if (mod && key === 'c' && chosen.length) copy(chosen);
    else if (mod && key === 'x' && chosen.length) cut(chosen);
    else if (mod && key === 'v' && clipboard() && !readOnly()) paste();
    else if (event.key === 'Delete' && chosen.length) askDelete(chosen);
    else if (event.key === 'F2' && chosen.length === 1) renameEntry(chosen[0]!);
    else if (event.key === 'Enter' && chosen.length === 1) openEntry(chosen[0]!);
    else if (event.key === 'Escape') clearSelection();
    else if ((event.key === 'Backspace' || (event.altKey && event.key === 'ArrowUp')) && listing()?.parent) {
      event.preventDefault();
      go(listing()!.parent!);
    } else if (event.altKey && event.key === 'ArrowLeft') history.back();
    else if (event.altKey && event.key === 'ArrowRight') history.forward();
    else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const list = visible();
      if (!list.length) return;
      const current = chosen.length ? list.indexOf(chosen.at(-1)!) : -1;
      const next = Math.min(list.length - 1, Math.max(0, current + (event.key === 'ArrowDown' ? 1 : -1)));
      select(list[next]!, event.shiftKey ? event : undefined);
      document.querySelector(`[data-path="${CSS.escape(list[next]!.path)}"]`)?.scrollIntoView({ block: 'nearest' });
    }
  }

  onMount(() => window.addEventListener('keydown', onKey));
  onCleanup(() => {
    window.removeEventListener('keydown', onKey);
    stopListening();
    searchAbort?.abort();
  });

  // ---- Pieces of the page ------------------------------------------------------------------

  const entryEvents = (entry: Entry) => ({
    'data-path': entry.path,
    draggable: true,
    onClick: (event: MouseEvent) => select(entry, event),
    onDblClick: () => openEntry(entry),
    onDragStart: (event: DragEvent) => dragStart(entry, event),
    onDragOver: (event: DragEvent) => dragOverFolder(entry, event),
    onDragLeave: () => dragLeaveFolder(entry),
    onDrop: (event: DragEvent) => void dropOnFolder(entry, event),
  });

  const SortArrow = (props: { column: SortKey }) => (
    <Show when={sortKey() === props.column}>
      <ArrowDownIcon class={cn('size-3.5', !sortDesc() && 'rotate-180')} />
    </Show>
  );

  const ListView = () => (
    <Table>
      <TableHeader class="bg-card sticky top-0 z-10">
        <TableRow>
          <TableHead class="w-10 pl-4">
            <Checkbox checked={allSelected()} aria-label="Select all" onChange={() => (allSelected() ? clearSelection() : selectAll())} />
          </TableHead>
          <TableHead>
            <button type="button" class="flex items-center gap-1" onClick={() => sortBy('name')}>
              Name
              <SortArrow column="name" />
            </button>
          </TableHead>
          <For each={SORT_COLUMNS}>
            {(column) => (
              <TableHead class={column.class}>
                <button type="button" class={cn('flex items-center gap-1', column.key === 'size' && 'ml-auto')} onClick={() => sortBy(column.key)}>
                  {column.label}
                  <SortArrow column={column.key} />
                </button>
              </TableHead>
            )}
          </For>
        </TableRow>
      </TableHeader>
      <TableBody>
        <For each={visible()}>
          {(entry) => (
            <TableRow
              {...entryEvents(entry)}
              data-state={selected().has(entry.path) ? 'selected' : undefined}
              class={cn('cursor-default select-none', dropTarget() === entry.path && 'bg-accent outline-primary outline-2 -outline-offset-2')}
            >
              <TableCell class="pl-4" onClick={(event) => event.stopPropagation()}>
                <Checkbox checked={selected().has(entry.path)} aria-label={`Select ${entry.name}`} onChange={(on) => toggleOne(entry, on)} />
              </TableCell>
              <TableCell class="w-full max-w-0">
                <span class="flex items-center gap-2.5">
                  <FileIcon entry={entry} size={22} />
                  <span class={cn('truncate', entry.hidden && 'text-muted-foreground')}>{entry.name}</span>
                  <Show when={entry.target}>
                    <span class="text-muted-foreground truncate font-mono text-xs">→ {entry.target}</span>
                  </Show>
                </span>
              </TableCell>
              <TableCell class="text-right tabular-nums">{isFolder(entry) ? '' : bytes(entry.size)}</TableCell>
              <TableCell class="text-muted-foreground whitespace-nowrap">{dateTime(entry.modified)}</TableCell>
              <TableCell class="text-muted-foreground font-mono text-xs" title={entry.mode}>
                {symbolic(entry.mode)}
              </TableCell>
              <TableCell class="text-muted-foreground max-w-32 truncate">{entry.owner}</TableCell>
            </TableRow>
          )}
        </For>
      </TableBody>
    </Table>
  );

  const GridView = () => (
    <div
      class="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-2 p-3"
      onClick={(event) => event.target === event.currentTarget && clearSelection()}
    >
      <For each={visible()}>
        {(entry) => (
          <div
            {...entryEvents(entry)}
            class={cn(
              'hover:bg-accent/60 flex cursor-default flex-col items-center gap-2 rounded-lg p-2 text-center select-none',
              selected().has(entry.path) && 'bg-accent',
              dropTarget() === entry.path && 'bg-accent outline-primary outline-2',
            )}
          >
            <div class="flex aspect-square w-full items-center justify-center overflow-hidden rounded-md">
              <Show when={thumbnail(entry)} fallback={<FileIcon entry={entry} size={64} open={dropTarget() === entry.path} />}>
                <img src={rawUrl(entry.path)} alt={entry.name} loading="lazy" class="bg-muted size-full rounded-md object-cover" />
              </Show>
            </div>
            <span class={cn('line-clamp-2 w-full text-xs break-all', entry.hidden && 'text-muted-foreground')}>{entry.name}</span>
          </div>
        )}
      </For>
    </div>
  );

  return (
    <>
      {/* Toolbar */}
      <div class="flex flex-wrap items-center gap-2">
        <ButtonGroup>
          <ToolButton label="Back" shortcut="Alt+←" onClick={() => history.back()}>
            <ArrowLeftIcon />
          </ToolButton>
          <ToolButton label="Forward" shortcut="Alt+→" onClick={() => history.forward()}>
            <ArrowRightIcon />
          </ToolButton>
          <ToolButton label="Up one folder" shortcut="Backspace" disabled={!listing()?.parent} onClick={() => listing()?.parent && go(listing()!.parent!)}>
            <ArrowUpIcon />
          </ToolButton>
          <ToolButton label="Refresh" onClick={() => void load(true)}>
            <Show when={loading()} fallback={<RefreshCwIcon />}>
              <Spinner />
            </Show>
          </ToolButton>
        </ButtonGroup>

        {/* Path bar */}
        <div class="min-w-0 flex-1">
          <Show
            when={!editingPath()}
            fallback={
              <form onSubmit={submitPath}>
                <Input
                  id="path-input"
                  value={typedPath()}
                  onValue={setTypedPath}
                  class="font-mono"
                  aria-label="Folder path"
                  autocomplete="off"
                  spellcheck={false}
                  onBlur={() => setEditingPath(false)}
                  onKeyDown={(event) => event.key === 'Escape' && setEditingPath(false)}
                />
              </form>
            }
          >
            <div
              class="border-input bg-card dark:bg-input/30 flex h-8 cursor-text items-center overflow-x-auto rounded-lg border px-2.5"
              title="Click to type a path"
              onClick={(event) => event.target === event.currentTarget && startEditingPath()}
            >
              <nav aria-label="Breadcrumb" class="shrink-0">
                <ol class="text-muted-foreground flex items-center gap-1 text-sm whitespace-nowrap">
                  <li class="flex items-center gap-1.5">
                    <FileIcon entry={{ name: '/', kind: 'directory', targetKind: null }} size={16} />
                    <Show when={crumbs().length} fallback={<span class="text-foreground font-mono">/</span>}>
                      <button type="button" class="hover:text-foreground font-mono" onClick={() => go('/')}>
                        /
                      </button>
                    </Show>
                  </li>
                  <For each={crumbs()}>
                    {(crumb, index) => (
                      <>
                        <Show when={index() > 0}>
                          <li role="presentation" aria-hidden="true">
                            <ChevronRightIcon class="size-3.5" />
                          </li>
                        </Show>
                        <li>
                          <Switch>
                            <Match when={!crumb}>
                              <button type="button" aria-label="Show the full path" class="hover:text-foreground flex" onClick={startEditingPath}>
                                <EllipsisIcon class="size-4" />
                              </button>
                            </Match>
                            <Match when={index() === crumbs().length - 1}>
                              <span class="text-foreground font-medium">{crumb!.name}</span>
                            </Match>
                            <Match when={crumb}>
                              <button type="button" class="hover:text-foreground" onClick={() => go(crumb!.path)}>
                                {crumb!.name}
                              </button>
                            </Match>
                          </Switch>
                        </li>
                      </>
                    )}
                  </For>
                </ol>
              </nav>
              <span class="h-full min-w-8 flex-1" onClick={startEditingPath} />
              <Button
                variant="ghost"
                size="icon-xs"
                aria-label={isFavourite() ? 'Remove from favourites' : 'Add to favourites'}
                onClick={() => (isFavourite() ? removeFavourite(path()) : addFavourite(path()))}
              >
                <StarIcon class={cn(isFavourite() && 'fill-[#f6b93b] text-[#d99a1e]')} />
              </Button>
            </div>
          </Show>
        </div>

        <div class="relative w-44">
          <SearchIcon class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2" />
          <Input value={filter()} onValue={setFilter} class="pl-8" placeholder="Filter this folder" aria-label="Filter this folder" />
        </div>
        <Button variant="outline" aria-pressed={searchOpen()} onClick={() => (searchOpen() ? closeSearch() : setSearchOpen(true))}>
          <SearchIcon data-icon="inline-start" />
          Search
        </Button>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <DropdownMenu>
          <DropdownMenuTrigger
            as={(p: Record<string, unknown>) => (
              <Button {...p} disabled={readOnly()}>
                <PlusIcon data-icon="inline-start" />
                New
              </Button>
            )}
          />
          <DropdownMenuContent>
            <DropdownMenuItem onSelect={newFolder}>
              <FolderPlusIcon /> Folder
            </DropdownMenuItem>
            <DropdownMenuItem onSelect={newFile}>
              <FilePlusIcon /> Text file
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => setFetchOpen(true)}>
              <GlobeIcon /> Download from a web address
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <DropdownMenu>
          <DropdownMenuTrigger
            as={(p: Record<string, unknown>) => (
              <Button {...p} variant="outline" disabled={readOnly()}>
                <UploadIcon data-icon="inline-start" />
                Upload
              </Button>
            )}
          />
          <DropdownMenuContent class="w-64">
            <DropdownMenuItem onSelect={() => fileInput.click()}>Files</DropdownMenuItem>
            <DropdownMenuItem onSelect={() => folderInput.click()}>A whole folder</DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuCheckboxItem checked={uploadConflict() === 'overwrite'} onChange={(on) => setUploadConflict(on ? 'overwrite' : 'rename')}>
              Replace files with the same name
            </DropdownMenuCheckboxItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <input ref={fileInput} type="file" multiple class="hidden" onChange={(event) => pickedFiles(event, false)} />
        <input ref={folderInput} type="file" {...{ webkitdirectory: true }} class="hidden" onChange={(event) => pickedFiles(event, true)} />
        <Show when={clipboard()}>
          {(held) => (
            <Button variant="outline" disabled={readOnly()} onClick={() => paste()}>
              <ClipboardPasteIcon data-icon="inline-start" />
              Paste {held().paths.length}
              <XIcon
                class="ml-1 opacity-60"
                onClick={(event) => {
                  event.stopPropagation();
                  setClipboardValue(null);
                }}
              />
            </Button>
          )}
        </Show>

        <Show when={selectedEntries().length}>
          <span class="text-muted-foreground ml-2 text-sm">
            {selectedEntries().length} selected
            <Show when={selectedSize()}>, {bytes(selectedSize())}</Show>
          </span>
          <ButtonGroup>
            <Button variant="outline" size="sm" onClick={() => copy(selectedEntries())}>
              <CopyIcon data-icon="inline-start" /> Copy
            </Button>
            <Button variant="outline" size="sm" onClick={() => cut(selectedEntries())}>
              <ScissorsIcon data-icon="inline-start" /> Cut
            </Button>
            <Button variant="outline" size="sm" onClick={() => download(selectedEntries())}>
              <DownloadIcon data-icon="inline-start" /> Download
            </Button>
          </ButtonGroup>
          <Button variant="outline" size="sm" onClick={() => askDelete(selectedEntries())}>
            <Trash2Icon data-icon="inline-start" /> Delete
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger
              as={(p: Record<string, unknown>) => (
                <Button {...p} variant="outline" size="icon-sm" aria-label="More actions">
                  <EllipsisIcon />
                </Button>
              )}
            />
            <DropdownMenuContent>
              <Show when={selectedEntries().length === 1}>
                <DropdownMenuItem onSelect={() => renameEntry(selectedEntries()[0]!)}>Rename</DropdownMenuItem>
              </Show>
              <DropdownMenuItem onSelect={() => askCompress(selectedEntries())}>Compress</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => askPermissions(selectedEntries())}>Permissions and owner</DropdownMenuItem>
              <DropdownMenuItem onSelect={() => copyPath(selectedEntries())}>Copy path</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <Button variant="ghost" size="icon-sm" aria-label="Clear selection" onClick={clearSelection}>
            <XIcon />
          </Button>
        </Show>

        <div class="ml-auto flex items-center gap-2">
          <DropdownMenu>
            <DropdownMenuTrigger
              as={(p: Record<string, unknown>) => (
                <Button {...p} variant="ghost" size="sm">
                  View
                </Button>
              )}
            />
            <DropdownMenuContent>
              <DropdownMenuCheckboxItem checked={showHidden()} onChange={setShowHidden}>
                Show hidden files
              </DropdownMenuCheckboxItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem onSelect={() => showDetails(path())}>Folder details</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <ToggleGroup value={view()} onChange={(value) => value && setView(value as 'list' | 'grid')} aria-label="Layout">
            <ToggleGroupItem value="list">
              <ListIcon aria-label="List" />
            </ToggleGroupItem>
            <ToggleGroupItem value="grid">
              <LayoutGridIcon aria-label="Grid" />
            </ToggleGroupItem>
          </ToggleGroup>
        </div>
      </div>

      {/* Search */}
      <Show when={searchOpen()}>
        <Card class="py-4">
          <CardContent class="px-4">
            <form class="flex flex-wrap items-end gap-3" onSubmit={runSearch}>
              <Field class="w-56">
                <FieldLabel for="search-text">Name</FieldLabel>
                <Input id="search-text" value={query().text} onValue={setField('text')} placeholder="report or *.bak" autocomplete="off" />
              </Field>
              <Field class="w-40">
                <FieldLabel for="search-ext">Extensions</FieldLabel>
                <Input id="search-ext" value={query().ext} onValue={setField('ext')} placeholder="zip, log" autocomplete="off" />
              </Field>
              <Field class="w-40">
                <FieldLabel>Size</FieldLabel>
                <Select value={query().size} onChange={setField('size')} options={SIZES} aria-label="Size" />
              </Field>
              <Show when={query().size === 'custom'}>
                <Field class="w-36">
                  <FieldLabel for="search-size-mb">MB or more</FieldLabel>
                  <Input
                    id="search-size-mb"
                    value={query().customSize}
                    onValue={setField('customSize')}
                    type="number"
                    min="0"
                    step="any"
                    inputmode="decimal"
                    placeholder="250"
                  />
                </Field>
              </Show>
              <Field class="w-48">
                <FieldLabel>Modified</FieldLabel>
                <Select value={query().age} onChange={setField('age')} options={AGES} aria-label="Modified" />
              </Field>
              <Show when={query().age === 'custom'}>
                <Field class="w-40">
                  <FieldLabel>Changed</FieldLabel>
                  <Select value={query().ageWay} onChange={setField('ageWay')} options={AGE_WAYS} aria-label="Changed" />
                </Field>
                <Field class="w-28">
                  <FieldLabel for="search-age-days">Days</FieldLabel>
                  <Input
                    id="search-age-days"
                    value={query().customAge}
                    onValue={setField('customAge')}
                    type="number"
                    min="1"
                    step="1"
                    inputmode="numeric"
                    placeholder="14"
                  />
                </Field>
              </Show>
              <Field class="w-36">
                <FieldLabel>Type</FieldLabel>
                <Select value={query().kind} onChange={setField('kind')} options={KINDS} aria-label="Type" />
              </Field>
              <Button type="submit" disabled={searching()}>
                <Show when={searching()}>
                  <Spinner data-icon="inline-start" />
                </Show>
                Search in {nameOf(path()) || '/'}
              </Button>
              <Show when={searching()}>
                <Button type="button" variant="outline" onClick={stopSearch}>
                  Stop
                </Button>
              </Show>
              <Button type="button" variant="ghost" onClick={closeSearch}>
                Close
              </Button>
            </form>
          </CardContent>
        </Card>
      </Show>

      <Show when={listing()?.protected}>
        <Alert>
          <LockIcon />
          <AlertDescription>{listing()!.protected} You can look and download, not change.</AlertDescription>
        </Alert>
      </Show>
      <Show when={error()}>
        <Alert variant="destructive">
          <AlertDescription>{error()}</AlertDescription>
        </Alert>
      </Show>

      <Show
        when={results()}
        fallback={
          /* Listing */
          <ContextMenu>
            <ContextMenuTrigger
              as="div"
              class={cn(
                'bg-card text-card-foreground relative flex min-h-80 flex-1 flex-col overflow-hidden rounded-[10px] text-sm',
                draggingFiles() && 'ring-primary ring-2',
              )}
              onContextMenu={onContextMenu}
              onDragOver={dragOverArea}
              onDragLeave={(event: DragEvent) => event.target === event.currentTarget && setDraggingFiles(false)}
              onDrop={(event: DragEvent) => void dropOnArea(event)}
              onClick={(event: MouseEvent) => event.target === event.currentTarget && clearSelection()}
            >
              <Show
                when={listing()}
                fallback={
                  <Show when={loading()}>
                    <div class="flex flex-col gap-2 p-4">
                      <For each={Array(10)}>{() => <Skeleton class="h-9" />}</For>
                    </div>
                  </Show>
                }
              >
                <Show
                  when={visible().length}
                  fallback={
                    <Empty class="flex-1">
                      <EmptyHeader>
                        <FileIcon entry={{ name: '', kind: 'directory', targetKind: null }} size={56} open />
                        <EmptyTitle>{filter() ? 'Nothing matches' : 'This folder is empty'}</EmptyTitle>
                        <EmptyDescription>
                          <Switch>
                            <Match when={filter()}>No name contains “{filter()}”.</Match>
                            <Match when={hiddenCount()}>
                              {hiddenCount()} hidden {hiddenCount() === 1 ? 'item' : 'items'}. Turn on “Show hidden files” in View.
                            </Match>
                            <Match when={!readOnly()}>Drop files here to upload them, or use New.</Match>
                          </Switch>
                        </EmptyDescription>
                      </EmptyHeader>
                    </Empty>
                  }
                >
                  <Show when={view() === 'grid'} fallback={<ListView />}>
                    <GridView />
                  </Show>
                </Show>

                <div class="text-muted-foreground bg-card sticky bottom-0 mt-auto flex justify-between gap-4 border-t px-4 py-2 text-xs">
                  <span>
                    {visible().length} {visible().length === 1 ? 'item' : 'items'}
                    <Show when={hiddenCount()}>, {hiddenCount()} hidden</Show>
                  </span>
                  <Show when={!readOnly()}>
                    <span>Drop files to upload · Ctrl-drag to copy</span>
                  </Show>
                </div>
              </Show>
            </ContextMenuTrigger>

            <ContextMenuContent class="w-60">
              <Show
                when={menuEntries().length}
                fallback={
                  <>
                    <ContextMenuItem disabled={readOnly()} onSelect={newFolder}>
                      New folder
                    </ContextMenuItem>
                    <ContextMenuItem disabled={readOnly()} onSelect={newFile}>
                      New text file
                    </ContextMenuItem>
                    <ContextMenuItem disabled={readOnly() || !clipboard()} onSelect={() => paste()}>
                      Paste <ContextMenuShortcut>Ctrl+V</ContextMenuShortcut>
                    </ContextMenuItem>
                    <ContextMenuItem disabled={readOnly()} onSelect={() => fileInput.click()}>
                      Upload files
                    </ContextMenuItem>
                    <ContextMenuSeparator />
                    <ContextMenuItem onSelect={selectAll}>
                      Select all <ContextMenuShortcut>Ctrl+A</ContextMenuShortcut>
                    </ContextMenuItem>
                    <ContextMenuItem onSelect={() => void load(true)}>Refresh</ContextMenuItem>
                    <ContextMenuItem onSelect={() => showDetails(path())}>Folder details</ContextMenuItem>
                  </>
                }
              >
                <Show when={single()}>
                  {(one) => (
                    <>
                      <ContextMenuItem onSelect={() => openEntry(one())}>Open</ContextMenuItem>
                      <Show when={one().kind === 'file' && openerFor(one()) !== 'text'}>
                        <ContextMenuItem onSelect={() => previewAsText(one())}>View as text</ContextMenuItem>
                      </Show>
                      <Show when={one().kind === 'file'}>
                        <ContextMenuItem onSelect={() => edit(one().path)}>
                          <PencilLineIcon /> Edit as text
                        </ContextMenuItem>
                      </Show>
                      <ContextMenuSeparator />
                    </>
                  )}
                </Show>
                <ContextMenuItem onSelect={() => copy(menuEntries())}>
                  Copy <ContextMenuShortcut>Ctrl+C</ContextMenuShortcut>
                </ContextMenuItem>
                <ContextMenuItem onSelect={() => cut(menuEntries())}>
                  Cut <ContextMenuShortcut>Ctrl+X</ContextMenuShortcut>
                </ContextMenuItem>
                <Show when={single() && isFolder(single()!) && clipboard()}>
                  <ContextMenuItem onSelect={() => paste(single()!.path)}>Paste into this folder</ContextMenuItem>
                </Show>
                <ContextMenuItem onSelect={() => download(menuEntries())}>{single()?.kind === 'file' ? 'Download' : 'Download as zip'}</ContextMenuItem>
                <ContextMenuSeparator />
                <Show when={single()}>
                  <ContextMenuItem onSelect={() => renameEntry(single()!)}>
                    Rename <ContextMenuShortcut>F2</ContextMenuShortcut>
                  </ContextMenuItem>
                </Show>
                <ContextMenuItem onSelect={() => askCompress(menuEntries())}>Compress</ContextMenuItem>
                <Show when={single() && openerFor(single()!) === 'archive'}>
                  <ContextMenuItem onSelect={() => openEntry(single()!)}>Look inside and extract</ContextMenuItem>
                </Show>
                <Show when={single() && !readOnly()}>
                  <ContextMenuItem onSelect={() => linkEntry(single()!)}>Create a link here</ContextMenuItem>
                </Show>
                <ContextMenuItem onSelect={() => askPermissions(menuEntries())}>Permissions and owner</ContextMenuItem>
                <Show when={single() && isFolder(single()!)}>
                  <ContextMenuItem onSelect={() => addFavourite(single()!.path)}>Add to favourites</ContextMenuItem>
                </Show>
                <ContextMenuItem onSelect={() => copyPath(menuEntries())}>Copy path</ContextMenuItem>
                <Show when={single()}>
                  <ContextMenuItem onSelect={() => showDetails(single()!.path)}>Details</ContextMenuItem>
                </Show>
                <ContextMenuSeparator />
                <ContextMenuItem variant="destructive" onSelect={() => askDelete(menuEntries())}>
                  Delete <ContextMenuShortcut>Del</ContextMenuShortcut>
                </ContextMenuItem>
              </Show>
            </ContextMenuContent>
          </ContextMenu>
        }
      >
        {(found) => (
          /* Search results */
          <Card class="gap-0 py-0">
            <div class="text-muted-foreground border-b px-4 py-3 text-sm">
              {found().results.length} found in {found().path}
              <Show when={found().truncated}> (stopped early: narrow the search to see everything)</Show>
            </div>
            <Show
              when={found().results.length}
              fallback={
                <Empty>
                  <EmptyHeader>
                    <EmptyTitle>Nothing found</EmptyTitle>
                    <EmptyDescription>Try a shorter name or fewer conditions.</EmptyDescription>
                  </EmptyHeader>
                </Empty>
              }
            >
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead class="pl-4">Name</TableHead>
                    <TableHead class="text-right">Size</TableHead>
                    <TableHead>Modified</TableHead>
                    <TableHead class="w-28 pr-4" />
                  </TableRow>
                </TableHeader>
                <TableBody>
                  <For each={found().results}>
                    {(result) => (
                      <TableRow class="cursor-default" onDblClick={() => openResult(result)}>
                        <TableCell class="w-full max-w-0 pl-4">
                          <span class="flex items-center gap-2.5">
                            <FileIcon entry={{ ...result, targetKind: null }} size={22} />
                            <span class="min-w-0">
                              <span class="block truncate font-medium">{result.name}</span>
                              <span class="text-muted-foreground block truncate font-mono text-xs">{parentOf(result.path)}</span>
                            </span>
                          </span>
                        </TableCell>
                        <TableCell class="text-right tabular-nums">{result.kind === 'directory' ? '' : bytes(result.size)}</TableCell>
                        <TableCell class="text-muted-foreground whitespace-nowrap">{dateTime(result.modified)}</TableCell>
                        <TableCell class="pr-4 text-right">
                          <Button variant="outline" size="xs" onClick={() => revealResult(result)}>
                            Show in folder
                          </Button>
                        </TableCell>
                      </TableRow>
                    )}
                  </For>
                </TableBody>
              </Table>
            </Show>
          </Card>
        )}
      </Show>

      <Show when={nameRequest()}>
        {(request) => <NameDialog open={nameOpen()} onOpenChange={setNameOpen} {...request()} />}
      </Show>
      <Show when={transfer()}>
        {(job) => <TransferDialog open={transferOpen()} onOpenChange={setTransferOpen} {...job()} onStarted={afterTransfer} />}
      </Show>
      <DeleteDialog open={deleteOpen()} onOpenChange={setDeleteOpen} paths={deletePaths()} onDone={() => void load(true)} />
      <PermissionsDialog open={permissionsOpen()} onOpenChange={setPermissionsOpen} entries={permissionEntries()} />
      <CompressDialog open={compressOpen()} onOpenChange={setCompressOpen} paths={compressPaths()} />
      <FetchDialog open={fetchOpen()} onOpenChange={setFetchOpen} dir={path()} />
      <DetailsSheet open={detailsOpen()} onOpenChange={setDetailsOpen} path={detailsPath()} />
      <ArchiveDialog open={archiveOpen()} onOpenChange={setArchiveOpen} path={archivePath()} />
      <PreviewDialog
        open={previewOpen()}
        onOpenChange={setPreviewOpen}
        entry={preview()?.entry ?? null}
        opener={preview()?.opener ?? 'other'}
        onEdit={(target) => {
          setPreviewOpen(false);
          edit(target);
        }}
      />
    </>
  );
}
