import { A, useLocation, useNavigate, type RouteSectionProps } from '@solidjs/router';
import { FoldersIcon, HistoryIcon, LogOutIcon, MoonIcon, SettingsIcon, SunIcon, Trash2Icon, XIcon } from 'lucide-solid';
import { For, onMount, Show } from 'solid-js';
import { Dynamic } from 'solid-js/web';
import { FileIcon } from '@/components/FileIcon';
import { JobsMenu } from '@/components/JobsMenu';
import { Button } from '@/components/ui/button';
import { Separator } from '@/components/ui/misc';
import {
  Sidebar, SidebarContent, SidebarFooter, SidebarGroup, SidebarGroupContent, SidebarGroupLabel, SidebarHeader, SidebarInset,
  SidebarMenu, SidebarMenuAction, SidebarMenuBadge, SidebarMenuButton, SidebarMenuItem, SidebarProvider, SidebarRail,
  SidebarTrigger,
} from '@/components/ui/sidebar';
import { post } from '@/lib/api';
import { favourites, loadFavourites, removeFavourite } from '@/lib/favourites';
import { loadUpdateState, setSignedIn, updateAvailable } from '@/lib/session';
import { mode, setTheme } from '@/lib/theme';

const LINKS = [
  { to: '/files', label: 'Files', icon: FoldersIcon },
  { to: '/trash', label: 'Trash', icon: Trash2Icon },
  { to: '/activity', label: 'Activity', icon: HistoryIcon },
];

const TITLES: Record<string, string> = { '/edit': 'Editor', '/trash': 'Trash', '/activity': 'Activity', '/settings': 'Settings' };

const label = (path: string) => (path === '/' ? 'Root (/)' : path.split('/').at(-1));
const filesHref = (path: string) => `/files?path=${encodeURIComponent(path)}`;

export default function AppLayout(props: RouteSectionProps) {
  const location = useLocation();
  const navigate = useNavigate();

  const currentFolder = () => {
    const value = new URLSearchParams(location.search).get('path');
    return location.pathname === '/files' && value ? value : null;
  };
  const pageTitle = () => (location.pathname === '/files' ? label(currentFolder() ?? '/') : TITLES[location.pathname] ?? '');

  async function signOut() {
    await post('/logout').catch(() => null);
    setSignedIn(false);
    navigate('/login');
  }

  onMount(() => {
    void loadUpdateState();
    void loadFavourites();
  });

  return (
    <SidebarProvider>
      <Sidebar collapsible="icon">
        <SidebarHeader>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton as={A} href="/files" size="lg">
                <div class="bg-primary text-primary-foreground flex aspect-square size-8 items-center justify-center rounded-lg">
                  <FoldersIcon class="size-4" />
                </div>
                <div class="grid flex-1 text-left leading-tight">
                  <span class="truncate font-semibold">Classeur</span>
                  <span class="text-muted-foreground truncate text-xs">File manager</span>
                </div>
              </SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarHeader>

        <SidebarContent>
          <SidebarGroup>
            <SidebarGroupContent>
              <SidebarMenu>
                <For each={LINKS}>
                  {(link) => (
                    <SidebarMenuItem>
                      <SidebarMenuButton
                        as={A}
                        href={link.to}
                        tooltip={link.label}
                        isActive={location.pathname === link.to && (link.to !== '/files' || !favourites().includes(currentFolder() ?? ''))}
                      >
                        <Dynamic component={link.icon} />
                        <span>{link.label}</span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  )}
                </For>
              </SidebarMenu>
            </SidebarGroupContent>
          </SidebarGroup>
          <Show when={favourites().length}>
            <SidebarGroup>
              <SidebarGroupLabel>Favourites</SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu>
                  <For each={favourites()}>
                    {(folder) => (
                      <SidebarMenuItem>
                        <SidebarMenuButton as={A} href={filesHref(folder)} title={folder} tooltip={folder} isActive={currentFolder() === folder}>
                          <FileIcon entry={{ name: folder, kind: 'directory', targetKind: null }} />
                          <span>{label(folder)}</span>
                        </SidebarMenuButton>
                        <SidebarMenuAction aria-label={`Remove ${folder} from favourites`} onClick={() => void removeFavourite(folder)}>
                          <XIcon />
                        </SidebarMenuAction>
                      </SidebarMenuItem>
                    )}
                  </For>
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          </Show>
        </SidebarContent>

        <SidebarFooter>
          <SidebarMenu>
            <SidebarMenuItem>
              <SidebarMenuButton as={A} href="/settings" tooltip="Settings" isActive={location.pathname === '/settings'}>
                <SettingsIcon />
                <span>Settings</span>
              </SidebarMenuButton>
              <Show when={updateAvailable()}>
                <SidebarMenuBadge>Update</SidebarMenuBadge>
              </Show>
            </SidebarMenuItem>
            <SidebarMenuItem>
              <SidebarMenuButton tooltip="Sign out" onClick={signOut}>
                <LogOutIcon />
                <span>Sign out</span>
              </SidebarMenuButton>
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarFooter>
        <SidebarRail />
      </Sidebar>

      <SidebarInset>
        <header class="bg-background/95 sticky top-0 z-20 flex h-14 shrink-0 items-center gap-2 border-b px-4 backdrop-blur">
          <SidebarTrigger class="-ml-1" />
          <Separator orientation="vertical" class="mr-2 h-4! self-center!" />
          <h1 class="min-w-0 truncate text-sm font-medium">{pageTitle()}</h1>
          <div class="ml-auto" />
          <JobsMenu />
          <Button
            variant="ghost"
            size="icon"
            aria-label={mode() === 'dark' ? 'Use light theme' : 'Use dark theme'}
            onClick={() => setTheme(mode() === 'dark' ? 'light' : 'dark')}
          >
            <Show when={mode() === 'dark'} fallback={<MoonIcon />}>
              <SunIcon />
            </Show>
          </Button>
        </header>
        <div class="flex w-full min-w-0 flex-1 flex-col gap-3 p-4 md:p-5">{props.children}</div>
      </SidebarInset>
    </SidebarProvider>
  );
}
