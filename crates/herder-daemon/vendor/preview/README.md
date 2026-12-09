# Bundled preview libraries

The hub's web viewer inlines these files into React artifact previews
(`crates/herder-daemon/src/hub/preview.rs`), and publishing inlines lucide icons into HTML
pages (`crates/herder-daemon/src/artifact_web`). They are compiled into the binary; nothing
loads from a CDN. Licenses are in [LICENSES](LICENSES).

| File | Source | SHA-256 |
| --- | --- | --- |
| `react.production.min.js` | `react@18.3.1`, `umd/react.production.min.js` | `d949f1c3687aedadcedac85261865f29b17cd273997e7f6b2bfc53b2f9d4c4dd` |
| `react-dom.production.min.js` | `react-dom@18.3.1`, `umd/react-dom.production.min.js` | `35f4f974f4b2bcd44da73963347f8952e341f83909e4498227d4e26b98f66f0d` |
| `sucrase.min.js` | `sucrase@3.35.1` `transform`, bundled with `esbuild@0.25.12` | `6608e3fc76a633ff8c3ba38dee965a9cd0cf18812a98794f8fa83a8b08418745` |
| `recharts.min.js` | `recharts@2.15.4`, `umd/Recharts.js` | `7eaf8c65bba4d3b6847bd00011c359605b528b5cb12e13fce09180bfa7bd456f` |
| `prop-types.min.js` | `prop-types@15.8.1`, `prop-types.min.js` | `e653471aba824786aee5dce1bcb5a86ed30c8518d346d2ace0460a5633a9cbdb` |
| `cn.min.js` | `clsx@2.1.1` and `tailwind-merge@3.7.3`, bundled with `esbuild@0.25.12` | `cd2745a352a3b8ce3fa9f167305c02d1751139b64921c1bf1fe7ef8f27442aeb` |
| `lucide-icons.txt` | `lucide-static@1.89.0` `icon-nodes.json` and `lucide-react@1.89.0` export names, by `lucide.cjs` | `13ccc77cb9fdf1592caf8f6521de4dfa1d0016ad65b8ba93f4a611d5b9e6f6df` |

React 18.3.1 is the last release with UMD builds; copy them unchanged from the npm tarballs,
as `recharts.min.js` (Recharts 2.x is the line models write for; its UMD build needs the
`React` and `PropTypes` globals) and `prop-types.min.js`.

`sucrase.min.js` bundles sucrase 3.35.1 with the versions npm resolved: `lines-and-columns@1.2.4`,
`ts-interface-checker@0.1.13`, `@jridgewell/gen-mapping@0.3.13`,
`@jridgewell/sourcemap-codec@1.6.0`, `@jridgewell/resolve-uri@3.1.3` and
`@jridgewell/trace-mapping@0.3.31`. Rebuild it in an empty directory:

```sh
npm init -y && npm install sucrase@3.35.1 esbuild@0.25.12
echo "export {transform} from 'sucrase';" > entry.js
npx esbuild entry.js --bundle --minify --format=iife --global-name=Sucrase --target=es2020 \
  --banner:js="/*! sucrase 3.35.1 transform() bundle. Licenses: LICENSES */" --outfile=sucrase.min.js
```

Rebuild `cn.min.js` the same way:

```sh
npm init -y && npm install clsx@2.1.1 tailwind-merge@3.7.3 esbuild@0.25.12
echo "export {clsx} from 'clsx'; export {twMerge} from 'tailwind-merge';" > entry.js
npx esbuild entry.js --bundle --minify --format=iife --global-name=HerderCn --target=es2020 \
  --banner:js="/*! clsx 2.1.1 and tailwind-merge 3.7.3 bundle. Licenses: LICENSES */" --outfile=cn.min.js
```

Regenerate `lucide-icons.txt` from the two unpacked npm tarballs (`npm pack`, then `tar xzf`):

```sh
node lucide.cjs lucide-static/package lucide-react/package > lucide-icons.txt
```

When you update a library, update its row, its section in LICENSES, `lucide::VERSION` for
lucide, and `docs/artifact-previews.md`, then run `design/artifacts/previews/check.cjs` and
`design/artifacts/web/check.cjs`.
