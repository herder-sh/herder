# Bundled preview libraries

The hub's web viewer inlines these files into every React artifact preview
(`crates/herder-daemon/src/hub/preview.rs`). They are compiled into the binary; previews
never load code from a CDN. Licenses are in [LICENSES](LICENSES).

| File | Source | SHA-256 |
| --- | --- | --- |
| `react.production.min.js` | `react@18.3.1`, `umd/react.production.min.js` | `d949f1c3687aedadcedac85261865f29b17cd273997e7f6b2bfc53b2f9d4c4dd` |
| `react-dom.production.min.js` | `react-dom@18.3.1`, `umd/react-dom.production.min.js` | `35f4f974f4b2bcd44da73963347f8952e341f83909e4498227d4e26b98f66f0d` |
| `sucrase.min.js` | `sucrase@3.35.1` `transform`, bundled with `esbuild@0.25.12` | `6608e3fc76a633ff8c3ba38dee965a9cd0cf18812a98794f8fa83a8b08418745` |

React 18.3.1 is the last release with UMD builds; copy them unchanged from the npm tarballs.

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

When you update a library, update its row, its section in LICENSES, and
`docs/artifact-previews.md`, then run `design/artifacts/previews/check.cjs`.
