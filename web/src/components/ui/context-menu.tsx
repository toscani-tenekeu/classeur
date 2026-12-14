// A right-click menu, on Kobalte's context menu. Same look as the dropdown menu.
import { ContextMenu as KContextMenu } from '@kobalte/core/context-menu';
import { splitProps, type ComponentProps, type JSX } from 'solid-js';
import { cn } from '@/lib/utils';

export const ContextMenu = KContextMenu;
/** The area that opens the menu on right click. Pass `as` to render another element or component. */
export const ContextMenuTrigger = KContextMenu.Trigger;

export function ContextMenuContent(props: { class?: string; children: JSX.Element }) {
  return (
    <KContextMenu.Portal>
      <KContextMenu.Content
        data-slot="context-menu-content"
        class={cn(
          'data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 data-closed:zoom-out-95 data-open:zoom-in-95 ring-foreground/10 bg-popover text-popover-foreground min-w-36 rounded-lg p-1 shadow-md ring-1 duration-100 z-50 max-h-(--kb-popper-content-available-height) origin-(--kb-menu-content-transform-origin) overflow-x-hidden overflow-y-auto outline-none',
          props.class,
        )}
      >
        {props.children}
      </KContextMenu.Content>
    </KContextMenu.Portal>
  );
}

type ItemProps = Omit<ComponentProps<typeof KContextMenu.Item>, 'class'> & { class?: string; variant?: 'default' | 'destructive' };

export function ContextMenuItem(props: ItemProps) {
  const [local, rest] = splitProps(props, ['class', 'variant']);
  return (
    <KContextMenu.Item
      data-slot="context-menu-item"
      data-variant={local.variant ?? 'default'}
      class={cn(
        'focus:bg-accent focus:text-accent-foreground data-highlighted:bg-accent data-highlighted:text-accent-foreground data-[variant=destructive]:text-destructive data-[variant=destructive]:focus:bg-destructive/10 dark:data-[variant=destructive]:focus:bg-destructive/20 data-[variant=destructive]:data-highlighted:bg-destructive/10 data-[variant=destructive]:*:[svg]:text-destructive gap-1.5 rounded-md px-1.5 py-1 text-sm [&_svg:not([class*=size-])]:size-4 relative flex cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0',
        local.class,
      )}
      {...rest}
    />
  );
}

export function ContextMenuSeparator(props: { class?: string }) {
  return <KContextMenu.Separator data-slot="context-menu-separator" class={cn('bg-border -mx-1 my-1 h-px border-none', props.class)} />;
}

export function ContextMenuShortcut(props: { class?: string; children: JSX.Element }) {
  return <span data-slot="context-menu-shortcut" class={cn('text-muted-foreground ml-auto text-xs tracking-widest', props.class)}>{props.children}</span>;
}
