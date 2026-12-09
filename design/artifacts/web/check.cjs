// Chromium check for the web artifact examples, through `herder artifact preview`. See README.md.
// Usage: HERDER=target/debug/herder CHROMIUM=/usr/bin/chromium node design/artifacts/web/check.cjs [out-dir]
// BEFORE_HERDER=<a herder built from an earlier main> also renders before/ with it.
const { spawn } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '../../..');
const herder = process.env.HERDER || path.join(root, 'target/debug/herder');
const out = path.resolve(process.argv[2] || path.join(__dirname, 'screenshots'));
fs.mkdirSync(out, { recursive: true });

const examples = [
  { dir: 'after', file: 'ci-report.html', herder },
  { dir: 'after', file: 'dashboard.tsx', herder },
  { dir: 'after', file: 'tool.html', herder },
];
if (process.env.BEFORE_HERDER) {
  for (const file of ['ci-report.html', 'dashboard.jsx', 'tool.html']) {
    examples.push({ dir: 'before', file, herder: process.env.BEFORE_HERDER });
  }
}

function preview(binary, file) {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, ['artifact', 'preview', file], { stdio: ['ignore', 'pipe', 'inherit'] });
    child.stdout.once('data', data => resolve({ child, url: data.toString().trim() }));
    child.once('exit', code => reject(new Error(`preview of ${file} exited ${code}`)));
  });
}

// Drives each new example once, in light at its width, and checks it responds.
const interact = {
  async 'dashboard.tsx'(page) {
    await page.getByRole('tab', { name: 'p50' }).click();
    assert.match(await page.innerText('body'), /Daily p50/);
    await page.getByRole('tab', { name: 'p50' }).press('ArrowRight');
    assert.match(await page.innerText('body'), /Daily p95/);
    await page.getByRole('combobox', { name: 'Range' }).click();
    await page.getByRole('option', { name: 'Last 7 days' }).click();
    assert.equal(await page.getByRole('combobox', { name: 'Range' }).textContent(), 'Last 7 days');
    assert.equal(await page.locator('.recharts-bar-rectangle').count(), 7);
  },
  async 'tool.html'(page) {
    await page.fill('#versions', '10');
    await page.check('input[name=storage][value="0.015"]');
    assert.equal(await page.textContent('#total'), '48.7');
    assert.match(await page.textContent('#answer'), /in R2/);
  },
  async 'ci-report.html'(page) {
    assert.equal(await page.locator('svg.lucide').count(), 15);
    assert.equal(await page.locator('[data-lucide]').count(), 0);
  },
};

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
  const shots = [];
  try {
    for (const { dir, file, herder: binary } of examples) {
      const { child, url } = await preview(binary, path.join(__dirname, dir, file));
      const name = `${dir}-${path.parse(file).name}`;
      try {
        for (const [label, width, height] of [['phone', 390, 844], ['desktop', 1280, 900]]) {
          for (const scheme of ['light', 'dark']) {
            const context = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, deviceScaleFactor: 2 });
            const page = await context.newPage();
            const requests = [];
            const errors = [];
            page.on('request', request => requests.push(request.url()));
            page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
            page.on('pageerror', error => errors.push(error.message));
            // The preview route serves the exact bytes the viewer's sandboxed frame shows,
            // under the same CSP.
            await page.goto(`${url}?view=preview`);
            await page.waitForTimeout(1200);
            const where = `${name} ${label} ${scheme}`;
            assert.deepEqual(requests.filter(request => !request.startsWith(url)), [], `${where} made network requests`);
            assert.deepEqual(errors, [], `${where} logged errors`);
            const { scroll, client } = await page.evaluate(() => ({
              scroll: document.documentElement.scrollWidth,
              client: document.documentElement.clientWidth,
            }));
            // before/ shows how pages were written without Tailwind; report its faults only.
            if (dir === 'after') assert.ok(scroll <= client, `${where} scrolls sideways: ${scroll} > ${client}`);
            else if (scroll > client) console.log(`note: ${where} scrolls sideways: ${scroll} > ${client}`);
            assert.doesNotMatch(await page.innerText('body'), /could not run/, `${where} failed to run`);
            const shot = path.join(out, `${name}-${width}-${scheme}.png`);
            await page.screenshot({ path: shot, fullPage: true });
            shots.push(shot);
            if (dir === 'after' && scheme === 'light') await interact[file](page);
            await context.close();
          }
        }
      } finally {
        child.kill('SIGINT');
      }
      console.log(`ok ${name}`);
    }
  } finally {
    await browser.close();
  }
  console.log(`${shots.length} screenshots in ${out}`);
})().catch(err => { console.error(err); process.exit(1); });
