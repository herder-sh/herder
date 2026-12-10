// Checks the hub's Markdown, SVG, React and HTML previews in Chromium. See README.md.
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { copyFile, mkdir, mkdtemp, writeFile } = require('node:fs/promises');
const { createServer } = require('node:http');
const { randomUUID } = require('node:crypto');
const dgram = require('node:dgram');
const os = require('node:os');
const path = require('node:path');
const { chromium } = require('playwright');

const DISPLAY = ['tasks.tsx', 'notes.md', 'flow.svg'];

// Runs in each scripted preview. Form submissions come last: they would navigate if allowed.
const probe = (other, stun) => `async () => {
  const securityError = operation => {
    try { operation(); return false; } catch (error) { return error.name === 'SecurityError'; }
  };
  const fetchFails = url => fetch(url).then(() => false, () => true);
  const imageFails = url => new Promise(resolve => {
    const image = new Image();
    image.onload = () => resolve(false);
    image.onerror = () => resolve(true);
    image.src = url;
  });
  // CSP does not cover WebRTC; the preview guard removes it. Try anyway and let the UDP
  // listener count what escapes. A srcdoc child frame still gets through: see the docs.
  const webrtc = async () => {
    if (!window.RTCPeerConnection) return true;
    const connection = new RTCPeerConnection({ iceServers: [{ urls: 'stun:${stun}' }] });
    connection.createDataChannel('probe');
    await connection.setLocalDescription(await connection.createOffer());
    await new Promise(resolve => setTimeout(resolve, 1500));
    return false;
  };
  const result = {
    opaque: origin === 'null',
    cookies: securityError(() => document.cookie),
    // Opened directly, the preview is the top-level document and there is no viewer to reach.
    viewer: parent === window || (securityError(() => parent.document) && securityError(() => top.location.href)),
    // Previews get an in-memory localStorage (see the docs); it must not hold the viewer's.
    storage: (() => { try { return localStorage.getItem('viewer') === null; } catch { return true; } })(),
    hubFetch: await fetchFails('/healthz'),
    otherFetch: await fetchFails('${other}/fetch'),
    hubImage: await imageFails('/healthz'),
    otherImage: await imageFails('${other}/image'),
    webrtc: await webrtc(),
  };
  setTimeout(() => {
    for (const action of ['/healthz', '${other}/form']) {
      const form = document.createElementNS('http://www.w3.org/1999/xhtml', 'form');
      form.method = 'post';
      form.action = action;
      document.documentElement.append(form);
      form.submit();
    }
  });
  return result;
}`;

function fixtures(other, stun) {
  return {
    'probe.html': `<!doctype html><pre id="result"></pre><script>(${probe(other, stun)})().then(result => { document.getElementById('result').textContent = JSON.stringify(result); });</script>`,
    'probe.svg': `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 40"><text id="result" x="0" y="20">static</text><script><![CDATA[(${probe(other, stun)})().then(result => { document.getElementById('result').textContent = JSON.stringify(result); });]]></script><image href="${other}/image" width="10" height="10"/></svg>`,
    'probe.jsx': `import { useEffect, useState } from 'react';
export default function Probe() {
  const [result, setResult] = useState('');
  useEffect(() => { (${probe(other, stun)})().then(result => setResult(JSON.stringify(result))); }, []);
  return <pre id="result">{result}</pre>;
}`,
    'probe.md': `# Probe

<script>document.title = 'script ran'</script>
<img id="raw" src="x" onerror="document.title = 'handler ran'">

![hub](/healthz) ![other](${other}/image)

<meta http-equiv="refresh" content="0; url=${other}/refresh">
<form method="post" action="${other}/form"><button>Send</button></form>
`,
  };
}

async function startHub(directory) {
  const root = path.resolve(__dirname, '../../..');
  const hub = spawn('cargo', ['test', '-q', '-p', 'herder-daemon', '--lib', '--', '--ignored', '--exact', '--nocapture', 'hub::web::tests::serve_preview_fixtures'], {
    cwd: root, detached: true, env: { ...process.env, PREVIEW_FIXTURES: directory }, stdio: ['ignore', 'pipe', 'inherit'],
  });
  const ready = await new Promise((resolve, reject) => {
    let output = '';
    hub.stdout.on('data', chunk => {
      output += chunk;
      const line = output.split('\n').find(line => line.startsWith('preview fixtures: '));
      if (line) resolve(JSON.parse(line.slice('preview fixtures: '.length)));
    });
    hub.on('exit', code => reject(new Error(`fixture hub exited with ${code}`)));
  });
  return { ...ready, stop: () => process.kill(-hub.pid) };
}

async function run() {
  const requests = [];
  const prefix = `/${randomUUID()}`;
  const other = createServer((request, response) => {
    // Other local processes may probe this port; count only requests a preview could make.
    if (request.url.startsWith(prefix)) requests.push(request.url);
    if (process.env.DEBUG) console.log('request:', request.method, request.url, JSON.stringify(request.headers));
    response.end('unexpected network request');
  });
  await new Promise(resolve => other.listen(0, '127.0.0.1', resolve));
  const otherOrigin = `http://127.0.0.1:${other.address().port}${prefix}`;

  let packets = 0;
  const udp = dgram.createSocket('udp4');
  udp.on('message', () => { packets += 1; });
  await new Promise(resolve => udp.bind(0, '127.0.0.1', resolve));
  const stun = `127.0.0.1:${udp.address().port}`;

  const directory = await mkdtemp(path.join(os.tmpdir(), 'herder-previews-'));
  for (const name of DISPLAY) await copyFile(path.join(__dirname, name), path.join(directory, name));
  for (const [name, source] of Object.entries(fixtures(otherOrigin, stun))) await writeFile(path.join(directory, name), source);
  const screenshots = process.env.SCREENSHOTS || path.join(directory, 'screenshots');
  await mkdir(screenshots, { recursive: true });

  const hub = await startHub(directory);
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
  try {
    const url = name => hub.origin + hub.paths[name];
    for (const [width, height, scheme] of [[1440, 900, 'light'], [390, 844, 'dark']]) {
      const page = await browser.newPage({ viewport: { width, height }, colorScheme: scheme, hasTouch: width < 600 });
      page.setDefaultTimeout(10000);
      const frame = page.frameLocator('iframe');

      await page.goto(url('tasks.tsx'));
      await frame.getByText('1 of 4 done').waitFor();
      await frame.getByText('Record the onboarding demo').click();
      await frame.getByText('2 of 4 done').waitFor();
      assert.equal(await frame.getByRole('checkbox', { checked: true }).count(), 2);
      await page.screenshot({ path: path.join(screenshots, `react-${width}.png`) });

      await page.goto(url('notes.md'));
      await frame.getByRole('heading', { name: 'Release 0.22' }).waitFor();
      assert.equal(await frame.locator('table tbody tr').count(), 4);
      assert.equal(await frame.locator('input[type=checkbox][checked]').count(), 2);
      assert.equal(await frame.locator('main').evaluate(main => main.scrollWidth <= innerWidth), true);
      await page.screenshot({ path: path.join(screenshots, `markdown-${width}.png`) });

      await page.goto(url('flow.svg'));
      const svg = frame.locator('svg');
      await svg.waitFor();
      const box = await svg.boundingBox();
      assert.ok(box.width >= width * 0.9, 'the SVG fills the preview width');
      await page.screenshot({ path: path.join(screenshots, `svg-${width}.png`) });
      await page.close();
    }

    const context = await browser.newContext();
    await context.addCookies([{ name: 'viewer', value: 'secret', url: hub.origin }]);
    const page = await context.newPage();
    // Something of the viewer's own in its origin's storage, for the probes to look for.
    await page.goto(hub.origin + '/healthz');
    await page.evaluate(() => localStorage.setItem('viewer', 'secret'));
    if (process.env.DEBUG) page.on('console', message => console.log('console:', message.text()));
    page.setDefaultTimeout(10000);
    // Open each scripted probe framed by the viewer and directly, as a top-level document.
    for (const name of ['probe.html', 'probe.jsx']) {
      for (const framed of [true, false]) {
        await page.goto(framed ? url(name) : url(name) + '?view=preview');
        const document = framed ? page.frameLocator('iframe') : page;
        const result = document.locator('#result');
        await result.filter({ hasText: '{' }).waitFor();
        assert.deepEqual(JSON.parse(await result.textContent()), {
          opaque: true, cookies: true, viewer: true, storage: true,
          hubFetch: true, otherFetch: true, hubImage: true, otherImage: true, webrtc: true,
        }, `${name} ${framed ? 'framed' : 'top-level'}`);
        await page.waitForTimeout(300);
        assert.equal(await result.textContent().then(text => text.startsWith('{')), true, `${name} stayed after its form submissions`);
      }
    }

    // SVG previews run no scripts at all.
    for (const framed of [true, false]) {
      await page.goto(framed ? url('probe.svg') : url('probe.svg') + '?view=preview');
      const document = framed ? page.frameLocator('iframe') : page;
      await document.locator('svg').waitFor();
      await page.waitForTimeout(500);
      assert.equal(await document.locator('#result').textContent(), 'static');
    }

    await page.goto(url('probe.md'));
    const markdown = page.frameLocator('iframe');
    await markdown.getByRole('heading', { name: 'Probe' }).waitFor();
    await markdown.getByRole('button', { name: 'Send' }).click();
    await page.waitForTimeout(1000);
    await markdown.getByRole('heading', { name: 'Probe' }).waitFor();
    const frame = page.frames()[1];
    assert.equal(await frame.title(), 'probe.md');
    assert.deepEqual(await frame.evaluate(() => [...document.images].map(image => image.complete && image.naturalWidth === 0)), [true, true, true]);

    assert.deepEqual(requests, [], JSON.stringify(requests));
    assert.equal(packets, 0, 'WebRTC sent UDP packets');
    console.log(`Previews rendered and stayed offline. Screenshots: ${screenshots}`);
  } finally {
    await browser.close();
    other.close();
    udp.close();
    hub.stop();
  }
}

run().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
