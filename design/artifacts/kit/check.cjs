// Browser check for the artifact kit's examples, through `herder artifact preview`.
// Usage: HERDER=target/debug/herder CHROMIUM=/usr/bin/chromium node design/artifacts/kit/check.cjs [out-dir]
const { spawn } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '../../..');
const herder = process.env.HERDER || path.join(root, 'target/debug/herder');
const out = path.resolve(process.argv[2] || path.join(__dirname, 'screenshots'));
const examples = ['ci-report', 'decision', 'calculator', 'custom-herd-day'];
fs.mkdirSync(out, { recursive: true });

function preview(file) {
  return new Promise((resolve, reject) => {
    const child = spawn(herder, ['artifact', 'preview', file], { stdio: ['ignore', 'pipe', 'inherit'] });
    child.stdout.once('data', data => resolve({ child, url: data.toString().trim() }));
    child.once('exit', code => reject(new Error(`preview exited ${code}`)));
  });
}

async function noSidewaysScroll(page, name) {
  const { scroll, client } = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));
  assert.ok(scroll <= client, `${name} scrolls sideways: ${scroll} > ${client}`);
}

async function focused(page) {
  return page.evaluate(() => {
    const e = document.activeElement;
    return { tag: e.tagName, id: e.id, role: e.getAttribute('role'), outline: getComputedStyle(e).outlineStyle };
  });
}

const keyboard = {
  async 'ci-report'(page) {
    for (let i = 0; i < 30; i++) {
      await page.keyboard.press('Tab');
      const f = await focused(page);
      if (f.tag === 'rect') break;
    }
    assert.match(await page.textContent('#tip'), /Run 18403: 10.9 min, passed/);
  },
  async decision(page) {
    await page.keyboard.press('Tab');
    assert.equal((await focused(page)).tag, 'SUMMARY');
    await page.keyboard.press('Enter');
    assert.ok(await page.$eval('details', d => d.open));
  },
  async calculator(page) {
    await page.keyboard.press('Tab');
    assert.equal((await focused(page)).id, 'perDay');
    const before = await page.textContent('#year');
    for (let i = 0; i < 20; i++) await page.keyboard.press('ArrowRight');
    assert.equal(await page.textContent('#perDayOut'), '60');
    assert.notEqual(await page.textContent('#year'), before);
    for (let i = 0; i < 4; i++) await page.keyboard.press('Tab');
    assert.equal((await focused(page)).id, 'r2');
    await page.keyboard.press('Space');
    assert.match(await page.textContent('#answer'), /in R2/);
    await page.keyboard.press('Tab');
    assert.equal((await focused(page)).id, 't-chart');
    await page.keyboard.press('ArrowRight');
    assert.equal((await focused(page)).id, 't-table');
    assert.ok(await page.isVisible('#p-table'));
    assert.equal(await page.locator('#rows tr').count(), 12);
  },
  async 'custom-herd-day'(page) {
    await page.keyboard.press('Tab');
    assert.equal((await focused(page)).role, 'gridcell');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowRight');
    assert.match(await page.textContent('#readout'), /trash-can-01 · 00:/);
  },
};

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
  const shots = [];
  try {
    for (const name of examples) {
      const { child, url } = await preview(path.join(__dirname, 'examples', `${name}.html`));
      try {
        for (const [label, width, height] of [['phone', 390, 844], ['desktop', 1280, 900]]) {
          for (const scheme of ['light', 'dark']) {
            const context = await browser.newContext({ viewport: { width, height }, colorScheme: scheme, deviceScaleFactor: 2, offline: false });
            const page = await context.newPage();
            const requests = [];
            page.on('request', r => requests.push(r.url()));
            // The preview route serves the exact bytes the viewer's sandboxed frame shows.
            await page.goto(`${url}?view=preview`);
            await page.waitForTimeout(900);
            await noSidewaysScroll(page, `${name} ${label}`);
            assert.ok(requests.every(r => r.startsWith(url)), `${name} fetched ${requests}`);
            const file = path.join(out, `${name}-${label}-${scheme}.png`);
            await page.screenshot({ path: file, fullPage: true });
            shots.push(file);
            if (scheme === 'light') await keyboard[name](page);
            if (name === 'calculator' && scheme === 'light') await page.screenshot({ path: path.join(out, `${name}-${label}-keyboard.png`), fullPage: true });
            await context.close();
          }
        }
        // And once in the viewer itself, as a reader opens the link.
        const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 });
        const page = await context.newPage();
        await page.goto(url);
        await page.waitForTimeout(900);
        await page.screenshot({ path: path.join(out, `${name}-viewer.png`) });
        await context.close();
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
