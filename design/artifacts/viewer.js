const versions = [
  { id: 3, label: 'v3 · Latest', minutes: 25, breakMinutes: 5, color: '#bdaaee' },
  { id: 2, label: 'v2', minutes: 20, breakMinutes: 5, color: '#a8d7be' },
  { id: 1, label: 'v1', minutes: 15, breakMinutes: 0, color: '#efc39b' },
].map(version => ({ ...version, source: timerSource(version) }));

function timerSource({ minutes, breakMinutes, color }) {
  return `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Focus Timer</title>
<style>
  * { box-sizing: border-box; }
  body {
    min-height: 100dvh;
    margin: 0;
    padding: 26px 14px;
    display: grid;
    place-items: center;
    background: radial-gradient(ellipse at 50% 0%, #333047, #1d1b28 68%);
    color: #f9f5ff;
    font: 15px system-ui, sans-serif;
  }
  main { width: min(100%, 360px); text-align: center; }
  .modes { display: flex; justify-content: center; gap: 8px; }
  button { font: inherit; cursor: pointer; min-height: 44px; }
  .modes button, #reset {
    color: #eee9fa;
    background: #2e2a3a;
    border: 1px solid #494357;
    border-radius: 99px;
    padding: 0 18px;
  }
  .modes [aria-pressed="true"] { border-color: ${color}; color: ${color}; }
  .dial {
    --progress: 100%;
    width: min(100%, 254px);
    aspect-ratio: 1;
    margin: 25px auto;
    border-radius: 50%;
    padding: 9px;
    background: conic-gradient(${color} var(--progress), #4a435b 0);
    box-shadow: 0 0 52px #bdaaee25;
    display: grid;
  }
  .face {
    border-radius: 50%;
    background: #221f30;
    display: grid;
    place-content: center;
  }
  #time { font-size: clamp(42px, 13vw, 64px); font-weight: 650; letter-spacing: -.075em; font-variant-numeric: tabular-nums; }
  #duration { color: #bdb4ce; }
  .actions { display: flex; justify-content: center; gap: 10px; }
  #toggle { min-width: 128px; border: 0; border-radius: 99px; background: ${color}; color: #211a2d; font-weight: 700; }
  :focus-visible { outline: 2px solid white; outline-offset: 3px; }
</style>
<main>
  <div class="modes" role="group" aria-label="Timer mode">
    <button data-minutes="${minutes}" aria-pressed="true">Focus</button>
    ${breakMinutes ? `<button data-minutes="${breakMinutes}" aria-pressed="false">Short break</button>` : ''}
  </div>
  <div class="dial">
    <div class="face">
      <output id="time" aria-live="off">${minutes}:00</output>
      <span id="duration">${minutes} min session</span>
    </div>
  </div>
  <div class="actions">
    <button id="toggle">Start</button>
    <button id="reset">Reset</button>
  </div>
</main>
<script>
  const modes = document.querySelectorAll('[data-minutes]');
  const time = document.querySelector('#time');
  const durationLabel = document.querySelector('#duration');
  const dial = document.querySelector('.dial');
  const toggle = document.querySelector('#toggle');
  let duration = ${minutes} * 60_000;
  let remaining = duration;
  let deadline, interval;

  function draw() {
    const seconds = Math.ceil(remaining / 1000);
    time.textContent = Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
    durationLabel.textContent = duration / 60_000 + ' min session';
    dial.style.setProperty('--progress', remaining / duration * 100 + '%');
  }

  function stop() {
    clearInterval(interval);
    interval = undefined;
    toggle.textContent = 'Start';
  }

  function reset() {
    stop();
    remaining = duration;
    draw();
  }

  function tick() {
    remaining = Math.max(0, deadline - performance.now());
    if (remaining === 0) stop();
    draw();
  }

  toggle.onclick = () => {
    if (interval !== undefined) {
      tick();
      stop();
      return;
    }
    if (remaining === 0) reset();
    deadline = performance.now() + remaining;
    interval = setInterval(tick, 100);
    toggle.textContent = 'Pause';
  };
  document.querySelector('#reset').onclick = reset;
  modes.forEach(mode => mode.onclick = () => {
    modes.forEach(button => button.setAttribute('aria-pressed', String(button === mode)));
    duration = Number(mode.dataset.minutes) * 60_000;
    reset();
  });
</script>
`;
}

// Prepend the policy before any artifact markup can load resources.
const previewPolicy = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; connect-src 'none'; base-uri 'none'; form-action 'none'";

function previewURL(source) {
  const policy = `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${previewPolicy}">`;
  return 'data:text/html;charset=utf-8,' + encodeURIComponent(policy + source.replace(/^<!doctype html>/i, ''));
}

const picker = document.querySelector('#version');
const preview = document.querySelector('#preview');
const source = document.querySelector('#source');
const previewButton = document.querySelector('#preview-button');
const codeButton = document.querySelector('#code-button');
const download = document.querySelector('#download');
let downloadURL;

function render(version) {
  const frame = document.createElement('iframe');
  frame.title = 'Focus Timer interactive preview';
  frame.setAttribute('sandbox', 'allow-scripts');
  frame.referrerPolicy = 'no-referrer';
  frame.src = previewURL(version.source);
  preview.replaceChildren(frame);
  source.querySelector('code').textContent = version.source;
  source.scrollTop = 0;
  source.scrollLeft = 0;
  const filename = `focus-timer-v${version.id}.html`;
  document.querySelector('#filename').textContent = filename;
  if (downloadURL) URL.revokeObjectURL(downloadURL);
  downloadURL = URL.createObjectURL(new Blob([version.source], { type: 'text/html;charset=utf-8' }));
  download.href = downloadURL;
  download.download = filename;
}

function showPreview(show) {
  preview.hidden = !show;
  source.hidden = show;
  previewButton.setAttribute('aria-pressed', String(show));
  codeButton.setAttribute('aria-pressed', String(!show));
}

versions.forEach(version => picker.add(new Option(version.label, version.id)));
picker.addEventListener('change', () => render(versions.find(version => version.id === Number(picker.value))));
previewButton.addEventListener('click', () => showPreview(true));
codeButton.addEventListener('click', () => showPreview(false));
render(versions[0]);
