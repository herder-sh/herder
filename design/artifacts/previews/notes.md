# Release 0.22

herder 0.22 previews more artifact formats in the hub's web viewer. Each preview runs in a
sandboxed frame with **no network access**, so it never acts as the person viewing it.

## What's new

| Format | Extension | Preview |
| --- | --- | --- |
| HTML | `.html`, `.htm` | The page itself, with its scripts |
| Markdown | `.md`, `.markdown` | Rendered on the hub, without scripts |
| SVG | `.svg` | The image, with any scripts sandboxed |
| React | `.jsx`, `.tsx` | Bundled React 18 and a JSX transform |

Everything else shows its source and offers a download.

## Try it

```tsx
export default function Hello() {
  return <h1>Hello from a preview</h1>;
}
```

- [x] Markdown typography in light and dark
- [x] Tables, task lists and footnotes[^gfm]
- [ ] Mermaid diagrams

> Raw HTML in Markdown still renders, but its scripts never run.

<details><summary>Supported imports</summary>

`react`, `react-dom` and `react-dom/client`.

</details>

[^gfm]: The GitHub-flavoured extensions pulldown-cmark supports.
