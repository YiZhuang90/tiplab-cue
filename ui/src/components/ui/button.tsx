import { cva, type VariantProps } from 'class-variance-authority';
import type { ButtonHTMLAttributes } from 'react';
import { cn } from '../../lib/utils';

const variants = cva('inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-md border border-transparent px-2.5 text-xs font-medium whitespace-nowrap transition-colors active:scale-[.97] focus-visible:outline-2 focus-visible:outline-ring disabled:cursor-default disabled:opacity-50 [&_svg]:size-3.5', {
  variants: {
    variant: {
      primary: 'bg-primary text-primary-foreground hover:opacity-90',
      outline: 'border-border bg-card hover:bg-accent',
      ghost: 'hover:bg-accent',
      icon: 'size-7 px-0 hover:bg-accent',
    },
  },
  defaultVariants: { variant: 'outline' },
});

export function Button({ variant, className, ...props }: ButtonHTMLAttributes<HTMLButtonElement> & VariantProps<typeof variants>) {
  return <button type="button" className={cn(variants({ variant }), className)} {...props} />;
}
