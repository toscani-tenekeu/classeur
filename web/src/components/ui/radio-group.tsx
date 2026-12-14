import { RadioGroup as KRadioGroup } from '@kobalte/core/radio-group';
import { For, Show } from 'solid-js';
import { cn } from '@/lib/utils';
import { LABEL_CLASS } from './field';

export type RadioOption = { value: string; label: string; description?: string };

/** One choice among a few, each with a label and an optional line under it. */
export function RadioGroup(props: { value: string; onChange: (value: string) => void; options: RadioOption[]; class?: string; 'aria-label'?: string }) {
  return (
    <KRadioGroup
      data-slot="radio-group"
      value={props.value}
      onChange={props.onChange}
      aria-label={props['aria-label']}
      class={cn('grid w-full gap-3', props.class)}
    >
      <For each={props.options}>
        {(option) => (
          <KRadioGroup.Item value={option.value} class="flex items-start gap-2">
            <KRadioGroup.ItemInput class="peer" />
            <KRadioGroup.ItemControl
              data-slot="radio-group-item"
              class="border-input text-primary dark:bg-input/30 data-checked:border-primary peer-focus-visible:border-ring peer-focus-visible:ring-ring/50 relative mt-0.5 flex aspect-square size-4 shrink-0 items-center justify-center rounded-full border outline-none peer-focus-visible:ring-3 after:absolute after:-inset-x-3 after:-inset-y-2"
            >
              <KRadioGroup.ItemIndicator class="bg-primary size-2 rounded-full" />
            </KRadioGroup.ItemControl>
            <div class="flex flex-col gap-1">
              <KRadioGroup.ItemLabel class={cn(LABEL_CLASS, 'leading-snug')}>{option.label}</KRadioGroup.ItemLabel>
              <Show when={option.description}>
                <KRadioGroup.ItemDescription class="text-muted-foreground text-sm">{option.description}</KRadioGroup.ItemDescription>
              </Show>
            </div>
          </KRadioGroup.Item>
        )}
      </For>
    </KRadioGroup>
  );
}
