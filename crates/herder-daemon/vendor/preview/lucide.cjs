// Writes lucide-icons.txt from the lucide-static and lucide-react npm packages. See README.md.
// Usage: node lucide.cjs <lucide-static dir> <lucide-react dir> > lucide-icons.txt
const fs = require('node:fs');
const path = require('node:path');

const [staticDir, reactDir] = process.argv.slice(2);
const nodes = JSON.parse(fs.readFileSync(path.join(staticDir, 'icon-nodes.json'), 'utf8'));
const reactExports = fs.readFileSync(path.join(reactDir, 'dist/esm/lucide-react.mjs'), 'utf8');

// Every name lucide-react exports for an icon, without its `Icon` and `Lucide` spellings.
const names = new Map();
for (const [, list, file] of reactExports.matchAll(/^export \{ (.*) \} from '\.\/icons\/([a-z0-9-]+)\.mjs';$/gm)) {
  const set = names.get(file) ?? new Set();
  for (const [, name] of list.matchAll(/default as (\w+)/g)) {
    if (!name.startsWith('Lucide') && !name.endsWith('Icon')) set.add(name);
  }
  names.set(file, set);
}

const escape = value => String(value).replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
const lines = [];
for (const name of Object.keys(nodes).sort()) {
  const aliases = names.get(name);
  if (!aliases) throw new Error(`lucide-react does not export ${name}`);
  const svg = nodes[name]
    .map(([tag, attrs]) => `<${tag}${Object.entries(attrs).map(([k, v]) => ` ${k}="${escape(v)}"`).join('')}/>`)
    .join('');
  if (svg.includes('\t') || svg.includes('\n')) throw new Error(`${name} has a tab or newline`);
  lines.push(`${name}\t${[...aliases].sort().join(',')}\t${svg}`);
}
process.stdout.write(lines.join('\n') + '\n');
