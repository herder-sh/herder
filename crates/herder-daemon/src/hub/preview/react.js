// Runs a React artifact inside its sandboxed preview frame. See docs/artifact-previews.md.
(() => {
  const root = document.getElementById('root');
  const fail = error => {
    const message = document.createElement('pre');
    message.style.cssText = 'margin:0;padding:16px;white-space:pre-wrap;font:13px/1.5 ui-monospace,monospace;color:#c4281c';
    message.textContent = 'This artifact could not run.\n\n' + (error instanceof Error ? error.message : String(error));
    document.body.replaceChildren(message);
  };
  // Shows the artifact's own render errors. Errors from other scripts in the frame, such as a
  // browser extension's, leave the artifact alone.
  class Boundary extends React.Component {
    constructor(props) { super(props); this.state = { error: null }; }
    static getDerivedStateFromError(error) { return { error }; }
    componentDidCatch(error) { fail(error); }
    render() { return this.state.error ? null : this.props.children; }
  }
  const bounded = element => React.createElement(Boundary, null, element);
  // lucide-react, with the icons the hub found named in the source.
  const lucide = icons => {
    const made = {};
    const component = (name, [file, elements]) => {
      const Icon = React.forwardRef(({ color = 'currentColor', size = 24, strokeWidth = 2, absoluteStrokeWidth, className, children, ...rest }, ref) =>
        React.createElement('svg', {
          ref,
          xmlns: 'http://www.w3.org/2000/svg',
          width: size,
          height: size,
          viewBox: '0 0 24 24',
          fill: 'none',
          stroke: color,
          strokeWidth: absoluteStrokeWidth ? (Number(strokeWidth) * 24) / Number(size) : strokeWidth,
          strokeLinecap: 'round',
          strokeLinejoin: 'round',
          className: ['lucide', `lucide-${file}`, className].filter(Boolean).join(' '),
          'aria-hidden': rest['aria-label'] || rest.title ? undefined : 'true',
          ...rest,
        }, ...elements.map(([tag, attributes], key) => React.createElement(tag, { key, ...attributes })), children));
      Icon.displayName = name;
      return Icon;
    };
    return new Proxy({}, {
      get(_, name) {
        if (name === '__esModule') return true;
        if (typeof name !== 'string') return undefined;
        if (Object.hasOwn(icons, name)) return (made[name] ??= component(name, icons[name]));
        if (/^[A-Z]/.test(name)) throw new Error(`lucide-react has no icon "${name}". Check the name at lucide.dev/icons.`);
        return undefined;
      },
    });
  };
  const UI = 'alert,badge,button,card,input,label,progress,select,separator,table,tabs,textarea';
  try {
    const { source, typescript } = JSON.parse(document.getElementById('herder-artifact').textContent);
    const { code } = Sucrase.transform(source, {
      transforms: typescript ? ['typescript', 'jsx', 'imports'] : ['jsx', 'imports'],
      jsxRuntime: 'automatic',
      production: true,
    });
    const element = (type, props, key) =>
      React.createElement(type, key === undefined ? props : { ...props, key });
    // Notes whether an artifact without a default export renders itself.
    let rendered = false;
    const dom = {
      ...ReactDOM,
      createRoot: (...args) => {
        rendered = true;
        const made = ReactDOM.createRoot(...args);
        return { render: element => made.render(bounded(element)), unmount: () => made.unmount() };
      },
      render: (element, ...rest) => { rendered = true; return ReactDOM.render(bounded(element), ...rest); },
    };
    const modules = {
      react: React,
      'react-dom': dom,
      'react-dom/client': dom,
      'react/jsx-runtime': { jsx: element, jsxs: element, Fragment: React.Fragment },
    };
    // The hub includes each library only when the artifact imports it.
    if (window.Recharts) modules.recharts = window.Recharts;
    if (window.HerderCn) {
      modules.clsx = { __esModule: true, default: HerderCn.clsx, clsx: HerderCn.clsx };
      modules['tailwind-merge'] = { twMerge: HerderCn.twMerge };
    }
    if (window.herderCn) modules['@/lib/utils'] = { cn: herderCn };
    for (const [name, exports] of Object.entries(window.herderUi ?? {})) modules[`@/components/ui/${name}`] = exports;
    const icons = document.getElementById('herder-icons');
    if (icons) modules['lucide-react'] = lucide(JSON.parse(icons.textContent));
    const module = { exports: {} };
    window.herderArtifact = {
      module,
      require: name => {
        if (Object.hasOwn(modules, name)) return modules[name];
        throw new Error(`Cannot import "${name}". Previews provide react, react-dom, recharts, lucide-react, clsx, tailwind-merge, @/lib/utils and @/components/ui/{${UI}}.`);
      },
    };
    // An inline script element runs under the preview's 'unsafe-inline' policy, without eval.
    let thrown;
    const capture = event => { thrown = event.error ?? event.message; event.stopImmediatePropagation(); };
    addEventListener('error', capture, true);
    const script = document.createElement('script');
    script.textContent = `(function (require, module, exports) {\n${code}\n})(herderArtifact.require, herderArtifact.module, herderArtifact.module.exports);`;
    document.head.append(script);
    removeEventListener('error', capture, true);
    if (thrown !== undefined) return fail(thrown);
    const App = module.exports.default;
    if (typeof App === 'function' || (App !== null && typeof App === 'object' && '$$typeof' in App)) {
      ReactDOM.createRoot(root).render(bounded(React.createElement(App)));
    } else if (!rendered) {
      fail('Export a component as default, or render into #root yourself.');
    }
  } catch (error) {
    fail(error);
  }
})();
