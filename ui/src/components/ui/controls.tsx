import * as Select from '@radix-ui/react-select';
import * as Switch from '@radix-ui/react-switch';
import * as Tooltip from '@radix-ui/react-tooltip';
import { Check, ChevronDown } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../../lib/utils';

export function Tip({ text, children }: { text: string; children: ReactNode }) {
  return <Tooltip.Root><Tooltip.Trigger asChild><span className="inline-flex shrink-0">{children}</span></Tooltip.Trigger><Tooltip.Portal>
    <Tooltip.Content sideOffset={5} className="z-50 rounded-md border border-border bg-card px-2 py-1 text-xs shadow-md">{text}</Tooltip.Content>
  </Tooltip.Portal></Tooltip.Root>;
}

export function Toggle({ children, className, ...props }: ComponentProps<typeof Switch.Root>) {
  return <Switch.Root data-active={props.checked ? 'true' : 'false'} className={cn('grid size-7 shrink-0 place-items-center rounded-md border border-transparent text-muted-foreground transition-colors hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring data-[active=true]:border-success/40 data-[active=true]:bg-success/15 data-[active=true]:text-success data-[state=checked]:border-success/40 data-[state=checked]:bg-success/15 data-[state=checked]:text-success [&_svg]:size-3.5', className)} {...props}>{children}</Switch.Root>;
}

export function Picker({ label, value, options, onChange }: { label: string; value: string; options: Array<{ id: string; name: string }>; onChange: (id: string) => void }) {
  return <Select.Root value={value} onValueChange={onChange}>
    <Select.Trigger aria-label={label} className="flex h-8 w-full min-w-0 items-center justify-between gap-1 rounded-md border border-input bg-card px-2 text-xs focus-visible:outline-2 focus-visible:outline-ring">
      <span className="truncate"><Select.Value placeholder={label} /></span><Select.Icon><ChevronDown className="size-3.5" strokeWidth={1.75} /></Select.Icon>
    </Select.Trigger>
    <Select.Portal><Select.Content position="popper" sideOffset={4} className="z-50 max-h-(--radix-select-content-available-height) min-w-(--radix-select-trigger-width) rounded-md border border-border bg-card p-1 text-xs shadow-md">
      <Select.Viewport>{options.map(option => <Select.Item key={option.id} value={option.id} className="relative flex min-h-7 cursor-pointer items-center rounded px-6 py-1 outline-none data-[highlighted]:bg-accent">
        <Select.ItemIndicator className="absolute left-1.5"><Check className="size-3.5" strokeWidth={1.75} /></Select.ItemIndicator><Select.ItemText>{option.name}</Select.ItemText>
      </Select.Item>)}</Select.Viewport>
    </Select.Content></Select.Portal>
  </Select.Root>;
}
