import { Popover as KPopover } from '@kobalte/core/popover';
import type { ComponentProps, JSX } from 'solid-js';
import { cn } from '@/lib/utils';

export function Popover(props: ComponentProps<typeof KPopover>) {
  return <KPopover gutter={4} {...props} />;
}

/** The element that opens the popover. Pass `as` to render another component (it receives the trigger's props). */
export const PopoverTrigger = KPopover.Trigger;

export function PopoverContent(props: { class?: string; children: JSX.Element }) {
  return (
    <KPopover.Portal>
      <KPopover.Content
        data-slot="popover-content"
        class={cn(
          'bg-popover text-popover-foreground data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 data-closed:zoom-out-95 data-open:zoom-in-95 ring-foreground/10 z-50 w-72 rounded-lg p-2.5 shadow-md ring-1 outline-hidden duration-100 origin-(--kb-popover-content-transform-origin)',
          props.class,
        )}
      >
        {props.children}
      </KPopover.Content>
    </KPopover.Portal>
  );
}
