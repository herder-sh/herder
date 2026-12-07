const assert = require('node:assert/strict');
const { readFile } = require('node:fs/promises');
const { createServer } = require('node:http');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { chromium } = require('playwright');

async function run() {
  const requests = [];
  const server = createServer((request, response) => {
    requests.push(request.url);
    response.end('unexpected network request');
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const endpoint = `http://127.0.0.1:${server.address().port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
  try {
    const url = pathToFileURL(path.join(__dirname, 'index.html')).href;
    for (const [name, width, height] of [['desktop', 1440, 900], ['phone', 390, 844]]) {
      const page = await browser.newPage({ viewport: { width, height }, offline: true, colorScheme: 'dark', hasTouch: name === 'phone' });
      await page.goto(url);
      const frame = page.frameLocator('iframe');
      await frame.getByText('25:00').waitFor();
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      assert.equal(await frame.locator('body').evaluate(body => body.scrollWidth), await frame.locator('body').evaluate(() => innerWidth));
      await page.screenshot({ path: path.join(__dirname, 'screenshots', name + '.png') });

      await frame.getByRole('button', { name: 'Short break' }).click();
      await frame.getByText('5:00', { exact: true }).waitFor();
      await frame.getByRole('button', { name: 'Start' }).click();
      await frame.getByText('4:59', { exact: true }).waitFor();
      await frame.getByRole('button', { name: 'Pause' }).click();
      await frame.getByRole('button', { name: 'Reset' }).click();
      await frame.getByText('5:00', { exact: true }).waitFor();

      await page.getByRole('button', { name: 'Code' }).click();
      await page.getByLabel('Version').selectOption('2');
      const source = page.locator('#source code');
      await source.waitFor();
      assert.match(await source.textContent(), /20:00/);
      const download = page.waitForEvent('download');
      await page.getByRole('link', { name: 'Download HTML' }).click();
      const file = await download;
      assert.equal(file.suggestedFilename(), 'focus-timer-v2.html');
      assert.equal(await readFile(await file.path(), 'utf8'), await source.textContent());
      await page.getByRole('button', { name: 'Preview' }).click();
      await frame.getByText('20:00').waitFor();
      await page.getByLabel('Version').selectOption('1');
      await frame.getByText('15:00').waitFor();
      await page.close();
    }

    // Leave the network online so a policy regression can reach the loopback server.
    const page = await browser.newPage();
    page.setDefaultTimeout(5000);
    await page.goto(url);
    const frame = page.frameLocator('iframe');
    const isolation = await frame.locator('body').evaluate(async (body, target) => {
      const blocked = operation => {
        try {
          operation();
          return false;
        } catch (error) {
          return error.name === 'SecurityError';
        }
      };
      const fetchBlocked = await fetch(target + '/fetch').then(() => false, () => true);
      const imageBlocked = await new Promise(resolve => {
        const img = new Image();
        img.onload = () => resolve(false);
        img.onerror = () => resolve(true);
        img.src = target + '/image';
        body.append(img);
      });
      return {
        opaque: origin === 'null',
        parentBlocked: blocked(() => parent.document.body),
        storageBlocked: blocked(() => localStorage.length),
        fetchBlocked,
        imageBlocked,
      };
    }, endpoint);
    assert.deepEqual(isolation, {
      opaque: true, parentBlocked: true, storageBlocked: true,
      fetchBlocked: true, imageBlocked: true,
    });

    await frame.locator('body').evaluate((body, target) => {
      const link = document.createElement('a');
      link.textContent = 'Navigate';
      link.href = target + '/navigation';
      body.prepend(link);
    }, endpoint);
    const blockedNavigation = page.waitForEvent('console', {
      predicate: message => message.text().includes(endpoint) && message.text().includes('frame-src'),
    });
    await frame.getByRole('link', { name: 'Navigate' }).click();
    await blockedNavigation;
    assert.deepEqual(requests, []);
    console.log('Offline interactions, versioned source and download, and sandbox checks passed.');
  } finally {
    await browser.close();
    server.close();
  }
}

run().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
