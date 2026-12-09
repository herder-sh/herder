// shadcn/ui-style components for React artifacts, importable as `@/components/ui/<name>`.
// Their props, parts and classes follow shadcn/ui (new-york style), so code written for
// shadcn renders as it would there. See docs/artifact-previews.md.
(() => {
  const h = React.createElement;
  const { forwardRef, createContext, useContext, useState, useId, useRef, useEffect, useLayoutEffect } = React;
  const cn = (...inputs) => HerderCn.twMerge(HerderCn.clsx(inputs));

  // A component made of one element with fixed classes, as most shadcn parts are.
  const part = (tag, base, name, extra) => {
    const component = forwardRef(({ className, ...props }, ref) =>
      h(tag, { ref, ...extra, ...props, className: cn(base, className) }));
    component.displayName = name;
    return component;
  };

  // `asChild`: render the one child element instead, with these props and classes merged in.
  const Slot = forwardRef(({ children, ...props }, ref) => {
    const child = React.Children.only(children);
    return React.cloneElement(child, {
      ...props,
      ...child.props,
      ref,
      className: cn(props.className, child.props.className),
      style: { ...props.style, ...child.props.style },
    });
  });

  // A small class-variance-authority: base classes plus one class list per chosen variant.
  const variants = (base, options, defaults) => ({ className, ...chosen } = {}) =>
    cn(base, ...Object.keys(options).map(key => options[key][chosen[key] ?? defaults[key]]), className);

  const svg = (body, className) => h('svg', {
    xmlns: 'http://www.w3.org/2000/svg', width: 24, height: 24, viewBox: '0 0 24 24', fill: 'none',
    stroke: 'currentColor', strokeWidth: 2, strokeLinecap: 'round', strokeLinejoin: 'round',
    className, 'aria-hidden': 'true', dangerouslySetInnerHTML: { __html: body },
  });
  const chevronDown = className => svg('<path d="m6 9 6 6 6-6"/>', className);
  const check = className => svg('<path d="M20 6 9 17l-5-5"/>', className);

  const buttonVariants = variants(
    'inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:size-4 [&_svg]:shrink-0',
    {
      variant: {
        default: 'bg-primary text-primary-foreground shadow hover:bg-primary/90',
        destructive: 'bg-destructive text-destructive-foreground shadow-sm hover:bg-destructive/90',
        outline: 'border border-input bg-background shadow-sm hover:bg-accent hover:text-accent-foreground',
        secondary: 'bg-secondary text-secondary-foreground shadow-sm hover:bg-secondary/80',
        ghost: 'hover:bg-accent hover:text-accent-foreground',
        link: 'text-primary underline-offset-4 hover:underline',
      },
      size: {
        default: 'h-9 px-4 py-2',
        sm: 'h-8 rounded-md px-3 text-xs',
        lg: 'h-10 rounded-md px-8',
        icon: 'h-9 w-9',
      },
    },
    { variant: 'default', size: 'default' },
  );
  const Button = forwardRef(({ className, variant, size, asChild = false, ...props }, ref) =>
    h(asChild ? Slot : 'button', { ref, ...props, className: buttonVariants({ variant, size, className }) }));
  Button.displayName = 'Button';

  const badgeVariants = variants(
    'inline-flex items-center gap-1 rounded-md border px-2.5 py-0.5 text-xs font-semibold transition-colors focus:outline-none focus:ring-2 focus:ring-ring focus:ring-offset-2 [&_svg]:size-3',
    {
      variant: {
        default: 'border-transparent bg-primary text-primary-foreground shadow',
        secondary: 'border-transparent bg-secondary text-secondary-foreground',
        destructive: 'border-transparent bg-destructive text-destructive-foreground shadow',
        outline: 'text-foreground',
      },
    },
    { variant: 'default' },
  );
  const Badge = ({ className, variant, ...props }) => h('div', { ...props, className: badgeVariants({ variant, className }) });

  const inputClasses = 'flex h-9 w-full rounded-md border border-input bg-transparent px-3 py-1 text-base shadow-sm transition-colors file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-foreground placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 md:text-sm';

  const alertVariants = variants(
    'relative w-full rounded-lg border px-4 py-3 text-sm [&>svg+div]:translate-y-[-3px] [&>svg]:absolute [&>svg]:left-4 [&>svg]:top-4 [&>svg]:size-4 [&>svg]:text-foreground [&>svg~*]:pl-7',
    {
      variant: {
        default: 'bg-background text-foreground',
        destructive: 'border-destructive/50 text-destructive dark:border-destructive [&>svg]:text-destructive',
      },
    },
    { variant: 'default' },
  );
  const Alert = forwardRef(({ className, variant, ...props }, ref) =>
    h('div', { ref, role: 'alert', ...props, className: alertVariants({ variant, className }) }));
  Alert.displayName = 'Alert';

  // Tabs: one value selected; arrow keys move between triggers and select, as Radix does.
  const TabsContext = createContext(null);
  const Tabs = forwardRef(({ defaultValue, value, onValueChange, orientation = 'horizontal', className, children, ...props }, ref) => {
    const [own, setOwn] = useState(defaultValue);
    const current = value !== undefined ? value : own;
    const select = next => {
      if (value === undefined) setOwn(next);
      onValueChange?.(next);
    };
    const id = useId();
    return h(TabsContext.Provider, { value: { current, select, id, orientation } },
      h('div', { ref, 'data-orientation': orientation, ...props, className }, children));
  });
  Tabs.displayName = 'Tabs';
  const TabsList = forwardRef(({ className, onKeyDown, ...props }, ref) => {
    const { orientation } = useContext(TabsContext);
    const keyDown = event => {
      onKeyDown?.(event);
      const keys = orientation === 'vertical' ? ['ArrowUp', 'ArrowDown'] : ['ArrowLeft', 'ArrowRight'];
      const tabs = [...event.currentTarget.querySelectorAll('[role=tab]:not([disabled])')];
      const at = tabs.indexOf(document.activeElement);
      if (at < 0) return;
      let next;
      if (event.key === keys[0]) next = (at - 1 + tabs.length) % tabs.length;
      else if (event.key === keys[1]) next = (at + 1) % tabs.length;
      else if (event.key === 'Home') next = 0;
      else if (event.key === 'End') next = tabs.length - 1;
      else return;
      event.preventDefault();
      tabs[next].focus();
      tabs[next].click();
    };
    return h('div', {
      ref, role: 'tablist', 'aria-orientation': orientation, ...props, onKeyDown: keyDown,
      className: cn('inline-flex h-9 items-center justify-center rounded-lg bg-muted p-1 text-muted-foreground', className),
    });
  });
  TabsList.displayName = 'TabsList';
  const TabsTrigger = forwardRef(({ value, className, onClick, ...props }, ref) => {
    const { current, select, id } = useContext(TabsContext);
    const active = current === value;
    return h('button', {
      ref, type: 'button', role: 'tab', id: `${id}-trigger-${value}`, 'aria-controls': `${id}-content-${value}`,
      'aria-selected': active, 'data-state': active ? 'active' : 'inactive', tabIndex: active ? 0 : -1, ...props,
      onClick: event => { onClick?.(event); if (!event.defaultPrevented) select(value); },
      className: cn('inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-md px-3 py-1 text-sm font-medium cursor-pointer ring-offset-background transition-all focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:pointer-events-none disabled:opacity-50 data-[state=active]:bg-background data-[state=active]:text-foreground data-[state=active]:shadow [&_svg]:size-4', className),
    });
  });
  TabsTrigger.displayName = 'TabsTrigger';
  const TabsContent = forwardRef(({ value, forceMount, className, ...props }, ref) => {
    const { current, id } = useContext(TabsContext);
    const active = current === value;
    if (!active && !forceMount) return null;
    return h('div', {
      ref, role: 'tabpanel', id: `${id}-content-${value}`, 'aria-labelledby': `${id}-trigger-${value}`, tabIndex: 0,
      'data-state': active ? 'active' : 'inactive', hidden: !active, ...props,
      className: cn('mt-2 ring-offset-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2', className),
    });
  });
  TabsContent.displayName = 'TabsContent';

  // Select: a button that opens a listbox of its items, closed by a choice, Escape, Tab or a
  // click outside. Item labels are read from the element tree, so SelectValue shows the
  // chosen item's text while the list is closed.
  const SelectContext = createContext(null);
  const labels = (children, found = new Map()) => {
    React.Children.forEach(children, child => {
      if (!React.isValidElement(child)) return;
      if (child.type === SelectItem) found.set(child.props.value, child.props.children);
      else if (child.props && child.props.children) labels(child.props.children, found);
    });
    return found;
  };
  const Select = ({ value, defaultValue, onValueChange, open, defaultOpen = false, onOpenChange, disabled, name, children }) => {
    const [own, setOwn] = useState(defaultValue);
    const [ownOpen, setOwnOpen] = useState(defaultOpen);
    const current = value !== undefined ? value : own;
    const isOpen = open !== undefined ? open : ownOpen;
    const trigger = useRef(null);
    const setOpen = next => {
      if (open === undefined) setOwnOpen(next);
      onOpenChange?.(next);
    };
    const select = next => {
      if (value === undefined) setOwn(next);
      onValueChange?.(next);
      setOpen(false);
      trigger.current?.focus();
    };
    const id = useId();
    return h(SelectContext.Provider, {
      value: { current, select, open: isOpen, setOpen, trigger, disabled, id, labels: labels(children) },
    }, children, name ? h('input', { type: 'hidden', name, value: current ?? '' }) : null);
  };
  const SelectTrigger = forwardRef(({ className, children, onClick, onKeyDown, ...props }, ref) => {
    const context = useContext(SelectContext);
    const setRef = node => {
      context.trigger.current = node;
      if (typeof ref === 'function') ref(node);
      else if (ref) ref.current = node;
    };
    return h('button', {
      ref: setRef, type: 'button', role: 'combobox', 'aria-expanded': context.open, 'aria-controls': `${context.id}-list`,
      'aria-haspopup': 'listbox', 'data-state': context.open ? 'open' : 'closed', disabled: context.disabled,
      'data-placeholder': context.current === undefined || context.current === '' ? '' : undefined, ...props,
      onClick: event => { onClick?.(event); context.setOpen(!context.open); },
      onKeyDown: event => {
        onKeyDown?.(event);
        if (['ArrowDown', 'ArrowUp'].includes(event.key)) { event.preventDefault(); context.setOpen(true); }
      },
      className: cn('flex h-9 w-full items-center justify-between gap-2 whitespace-nowrap rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-sm ring-offset-background cursor-pointer data-[placeholder]:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring disabled:cursor-not-allowed disabled:opacity-50 [&>span]:line-clamp-1 [&_svg]:size-4 [&_svg]:shrink-0', className),
    }, children, chevronDown('size-4 opacity-50'));
  });
  SelectTrigger.displayName = 'SelectTrigger';
  const SelectValue = ({ placeholder, className }) => {
    const { current, labels } = useContext(SelectContext);
    const chosen = current !== undefined && current !== '' && labels.has(current);
    return h('span', { className: cn('pointer-events-none truncate text-left', className) }, chosen ? labels.get(current) : placeholder);
  };
  const SelectContent = forwardRef(({ className, children, position, ...props }, ref) => {
    const context = useContext(SelectContext);
    const list = useRef(null);
    const [place, setPlace] = useState(null);
    useLayoutEffect(() => {
      if (!context.open || !context.trigger.current) return;
      const rect = context.trigger.current.getBoundingClientRect();
      const below = innerHeight - rect.bottom;
      const up = below < 240 && rect.top > below;
      setPlace({
        left: Math.max(8, Math.min(rect.left, innerWidth - Math.max(rect.width, 128) - 8)),
        minWidth: rect.width,
        top: up ? undefined : rect.bottom + 4,
        bottom: up ? innerHeight - rect.top + 4 : undefined,
        maxHeight: Math.min(384, (up ? rect.top : below) - 12),
        side: up ? 'top' : 'bottom',
      });
    }, [context.open]);
    useEffect(() => {
      if (!context.open || !list.current) return;
      const options = [...list.current.querySelectorAll('[role=option]:not([data-disabled])')];
      (options.find(option => option.getAttribute('aria-selected') === 'true') ?? options[0])?.focus();
      const outside = event => {
        if (!list.current?.contains(event.target) && !context.trigger.current?.contains(event.target)) context.setOpen(false);
      };
      const away = event => { if (!list.current?.contains(event.target)) context.setOpen(false); };
      document.addEventListener('pointerdown', outside);
      addEventListener('resize', away);
      document.addEventListener('scroll', away, true);
      return () => {
        document.removeEventListener('pointerdown', outside);
        removeEventListener('resize', away);
        document.removeEventListener('scroll', away, true);
      };
    }, [context.open, place]);
    if (!context.open || !place) return null;
    const keyDown = event => {
      const options = [...list.current.querySelectorAll('[role=option]:not([data-disabled])')];
      const at = options.indexOf(document.activeElement);
      let next;
      if (event.key === 'ArrowDown') next = Math.min(at + 1, options.length - 1);
      else if (event.key === 'ArrowUp') next = Math.max(at - 1, 0);
      else if (event.key === 'Home') next = 0;
      else if (event.key === 'End') next = options.length - 1;
      else if (event.key === 'Escape') { event.preventDefault(); context.setOpen(false); context.trigger.current?.focus(); return; }
      else if (event.key === 'Tab') { context.setOpen(false); return; }
      else return;
      event.preventDefault();
      options[next]?.focus();
    };
    const { side, ...style } = place;
    return ReactDOM.createPortal(h('div', {
      ref: node => { list.current = node; if (typeof ref === 'function') ref(node); else if (ref) ref.current = node; },
      id: `${context.id}-list`, role: 'listbox', 'data-state': 'open', 'data-side': side, onKeyDown: keyDown, ...props,
      style: { position: 'fixed', ...style },
      className: cn('z-50 min-w-[8rem] overflow-y-auto overflow-x-hidden rounded-md border bg-popover p-1 text-popover-foreground shadow-md', className),
    }, children), document.body);
  });
  SelectContent.displayName = 'SelectContent';
  const SelectItem = forwardRef(({ value, disabled, className, children, ...props }, ref) => {
    const context = useContext(SelectContext);
    const selected = context.current === value;
    const choose = () => { if (!disabled) context.select(value); };
    return h('div', {
      ref, role: 'option', 'aria-selected': selected, tabIndex: -1, 'data-state': selected ? 'checked' : 'unchecked',
      'data-disabled': disabled ? '' : undefined, ...props,
      onClick: choose,
      onKeyDown: event => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); choose(); } },
      onPointerMove: event => event.currentTarget.focus(),
      className: cn('relative flex w-full cursor-default select-none items-center gap-2 rounded-sm py-1.5 pl-2 pr-8 text-sm outline-none focus:bg-accent focus:text-accent-foreground data-[disabled]:pointer-events-none data-[disabled]:opacity-50 [&_svg]:size-4 [&_svg]:shrink-0', className),
    }, h('span', { className: 'absolute right-2 flex h-3.5 w-3.5 items-center justify-center' }, selected ? check('size-4') : null), children);
  });
  SelectItem.displayName = 'SelectItem';

  const Separator = forwardRef(({ className, orientation = 'horizontal', decorative = true, ...props }, ref) =>
    h('div', {
      ref, role: decorative ? 'none' : 'separator', 'aria-orientation': decorative ? undefined : orientation,
      'data-orientation': orientation, ...props,
      className: cn('shrink-0 bg-border', orientation === 'horizontal' ? 'h-[1px] w-full' : 'h-full w-[1px]', className),
    }));
  Separator.displayName = 'Separator';

  const Progress = forwardRef(({ className, value, max = 100, ...props }, ref) =>
    h('div', {
      ref, role: 'progressbar', 'aria-valuemin': 0, 'aria-valuemax': max, 'aria-valuenow': value ?? undefined, ...props,
      className: cn('relative h-2 w-full overflow-hidden rounded-full bg-primary/20', className),
    }, h('div', {
      className: 'h-full w-full flex-1 bg-primary transition-all',
      style: { transform: `translateX(-${100 - Math.max(0, Math.min(100, ((value || 0) / max) * 100))}%)` },
    })));
  Progress.displayName = 'Progress';

  const Table = forwardRef(({ className, ...props }, ref) =>
    h('div', { className: 'relative w-full overflow-auto' },
      h('table', { ref, ...props, className: cn('w-full caption-bottom text-sm', className) })));
  Table.displayName = 'Table';

  window.herderUi = {
    button: { Button, buttonVariants },
    badge: { Badge, badgeVariants },
    card: {
      Card: part('div', 'rounded-xl border bg-card text-card-foreground shadow', 'Card'),
      CardHeader: part('div', 'flex flex-col space-y-1.5 p-6', 'CardHeader'),
      CardTitle: part('div', 'font-semibold leading-none tracking-tight', 'CardTitle'),
      CardDescription: part('div', 'text-sm text-muted-foreground', 'CardDescription'),
      CardContent: part('div', 'p-6 pt-0', 'CardContent'),
      CardFooter: part('div', 'flex items-center p-6 pt-0', 'CardFooter'),
    },
    input: { Input: part('input', inputClasses, 'Input') },
    textarea: {
      Textarea: part('textarea', 'flex min-h-[60px] w-full rounded-md border border-input bg-transparent px-3 py-2 text-base shadow-sm placeholder:text-muted-foreground focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50 md:text-sm', 'Textarea'),
    },
    label: {
      Label: part('label', 'text-sm font-medium leading-none peer-disabled:cursor-not-allowed peer-disabled:opacity-70', 'Label'),
    },
    tabs: { Tabs, TabsList, TabsTrigger, TabsContent },
    table: {
      Table,
      TableHeader: part('thead', '[&_tr]:border-b', 'TableHeader'),
      TableBody: part('tbody', '[&_tr:last-child]:border-0', 'TableBody'),
      TableFooter: part('tfoot', 'border-t bg-muted/50 font-medium [&>tr]:last:border-b-0', 'TableFooter'),
      TableRow: part('tr', 'border-b transition-colors hover:bg-muted/50 data-[state=selected]:bg-muted', 'TableRow'),
      TableHead: part('th', 'h-10 px-2 text-left align-middle font-medium text-muted-foreground [&:has([role=checkbox])]:pr-0', 'TableHead'),
      TableCell: part('td', 'p-2 align-middle [&:has([role=checkbox])]:pr-0', 'TableCell'),
      TableCaption: part('caption', 'mt-4 text-sm text-muted-foreground', 'TableCaption'),
    },
    alert: {
      Alert,
      AlertTitle: part('h5', 'mb-1 font-medium leading-none tracking-tight', 'AlertTitle'),
      AlertDescription: part('div', 'text-sm [&_p]:leading-relaxed', 'AlertDescription'),
    },
    select: {
      Select,
      SelectGroup: part('div', '', 'SelectGroup', { role: 'group' }),
      SelectValue,
      SelectTrigger,
      SelectContent,
      SelectLabel: part('div', 'px-2 py-1.5 text-sm font-semibold', 'SelectLabel'),
      SelectItem,
      SelectSeparator: part('div', '-mx-1 my-1 h-px bg-muted', 'SelectSeparator'),
    },
    separator: { Separator },
    progress: { Progress },
  };
  window.herderCn = cn;
})();
