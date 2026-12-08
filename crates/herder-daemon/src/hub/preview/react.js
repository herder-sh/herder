// Runs a React artifact inside its sandboxed preview frame. See docs/artifact-previews.md.
(() => {
  const root = document.getElementById('root');
  const fail = error => {
    const message = document.createElement('pre');
    message.style.cssText = 'margin:0;padding:16px;white-space:pre-wrap;font:13px/1.5 ui-monospace,monospace;color:#c4281c';
    message.textContent = 'This artifact could not run.\n\n' + (error instanceof Error ? error.message : String(error));
    document.body.replaceChildren(message);
  };
  // React reports render errors asynchronously; show them unless the artifact still renders.
  addEventListener('error', event => {
    if (!root.hasChildNodes()) fail(event.error ?? event.message);
  });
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
      createRoot: (...args) => { rendered = true; return ReactDOM.createRoot(...args); },
      render: (...args) => { rendered = true; return ReactDOM.render(...args); },
    };
    const modules = {
      react: React,
      'react-dom': dom,
      'react-dom/client': dom,
      'react/jsx-runtime': { jsx: element, jsxs: element, Fragment: React.Fragment },
    };
    const module = { exports: {} };
    window.herderArtifact = {
      module,
      require: name => {
        if (Object.hasOwn(modules, name)) return modules[name];
        throw new Error(`Cannot import "${name}". Previews provide react, react-dom and react-dom/client only.`);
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
      ReactDOM.createRoot(root).render(React.createElement(App));
    } else if (!rendered) {
      fail('Export a component as default, or render into #root yourself.');
    }
  } catch (error) {
    fail(error);
  }
})();
