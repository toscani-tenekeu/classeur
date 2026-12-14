import { Navigate, useLocation, useNavigate, type RouteDefinition, type RouteSectionProps } from '@solidjs/router';
import { createEffect, createResource, lazy, Show } from 'solid-js';
import { Toaster } from '@/components/ui/sonner';
import { whenSignedOut } from '@/lib/api';
import { loadSession, setSignedIn, signedIn } from '@/lib/session';

const OPEN = ['/login', '/setup'];

export const routes: RouteDefinition[] = [
  { path: '/login', component: lazy(() => import('@/pages/Login')) },
  { path: '/setup', component: lazy(() => import('@/pages/Setup')) },
  {
    path: '/',
    component: lazy(() => import('@/components/AppLayout')),
    children: [
      { path: '/', component: () => <Navigate href="/files" /> },
      { path: '/files', component: lazy(() => import('@/pages/Explorer')) },
      { path: '/edit', component: lazy(() => import('@/pages/Editor')) },
      { path: '/trash', component: lazy(() => import('@/pages/Trash')) },
      { path: '/activity', component: lazy(() => import('@/pages/Activity')) },
      { path: '/settings', component: lazy(() => import('@/pages/Settings')) },
    ],
  },
  { path: '*', component: () => <Navigate href="/files" /> },
];

const NAMES: Record<string, string> = {
  '/login': 'Sign in',
  '/setup': 'Setup',
  '/edit': 'Editor',
  '/trash': 'Trash',
  '/activity': 'Activity',
  '/settings': 'Settings',
};

/** The router's root: sends signed-out visitors to the sign-in page and keeps the tab title in step. */
export function App(props: RouteSectionProps) {
  const location = useLocation();
  const navigate = useNavigate();
  const [session] = createResource(loadSession);
  const open = () => OPEN.includes(location.pathname);

  createEffect(() => {
    if (session.loading) return;
    if (!open() && signedIn() === false) navigate('/login', { replace: true });
  });

  createEffect(() => {
    let title = NAMES[location.pathname] ?? '';
    if (location.pathname === '/files') {
      const path = new URLSearchParams(location.search).get('path');
      title = path ? path.split('/').at(-1) || '/' : 'Files';
    }
    // The editor sets the file's own name once it has loaded it.
    if (location.pathname !== '/edit') document.title = title ? `${title} · Classeur` : 'Classeur';
  });

  whenSignedOut(() => {
    setSignedIn(false);
    if (!open()) navigate('/login');
  });

  return (
    <>
      <Show when={open() || signedIn() === true}>{props.children}</Show>
      <Toaster />
    </>
  );
}
