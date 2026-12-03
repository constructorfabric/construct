/* global console, process */
// A stand-in for a proctoring site, for trying the Glasshouse page without any real exam:
// `node demo/stand-in-site.mjs [port]`. It asks for the camera, the microphone and a share of the
// screen, tries a permission that must stay refused, and prints what each one answered.
import { createServer } from 'node:http';

export const PORT = Number(process.argv[2] ?? 8765);

const page = `<!doctype html><meta charset="utf-8"><title>Stand-in site</title>
<style>body{font:16px system-ui;margin:2rem}li{margin:.4rem 0}video{width:320px;border:1px solid #888}code{background:#eee;padding:0 .3em}</style>
<h1>Stand-in proctoring site</h1>
<p>Origin: <code id="origin"></code></p>
<button id="start">Start camera, microphone and screen</button>
<ul id="log"></ul>
<video id="cam" autoplay muted playsinline></video> <video id="screen" autoplay muted playsinline></video>
<script>
const log = (name, value) => {
  const li = document.createElement('li');
  li.textContent = name + ': ' + value;
  document.getElementById('log').append(li);
  fetch('/report', { method: 'POST', body: JSON.stringify({ name, value, origin: location.origin }) });
};
document.getElementById('origin').textContent = location.origin;
async function ask(name, fn) {
  try { log(name, await fn()); } catch (error) { log(name, 'refused: ' + (error && error.name)); }
}
window.runChecks = async () => {
  await ask('camera+microphone', async () => {
    const stream = await navigator.mediaDevices.getUserMedia({ video: true, audio: true });
    document.getElementById('cam').srcObject = stream;
    return 'ok, tracks ' + stream.getTracks().map((track) => track.kind).join('+');
  });
  await ask('screen', async () => {
    const stream = await navigator.mediaDevices.getDisplayMedia({ video: true });
    document.getElementById('screen').srcObject = stream;
    const settings = stream.getVideoTracks()[0].getSettings();
    return 'ok, ' + settings.width + 'x' + settings.height;
  });
  await ask('geolocation', () => new Promise((resolve, reject) =>
    navigator.geolocation.getCurrentPosition(() => resolve('ok'), (error) => reject(new Error(error.message)))));
  await ask('notifications', async () => await Notification.requestPermission());
  await ask('window.print', async () => { window.print(); return 'called'; });
};
document.getElementById('start').onclick = () => window.runChecks();
</script>`;

/** Starts the site; `reports` collects every answer the page posted, `hits` every path asked for. */
export function startSite(port = PORT) {
  const reports = [];
  const hits = [];
  const server = createServer((request, response) => {
    hits.push(request.url ?? '');
    if (request.method === 'GET') console.log(`[hit] ${request.headers.host}${request.url}`);
    if (request.method === 'POST' && request.url === '/report') {
      let body = '';
      request.on('data', (chunk) => (body += chunk));
      request.on('end', () => {
        const report = JSON.parse(body);
        reports.push(report);
        console.log(`[report] ${report.origin} ${report.name}: ${report.value}`);
        response.end('ok');
      });
      return;
    }
    response.setHeader('content-type', 'text/html; charset=utf-8');
    response.end(page);
  });
  return new Promise((resolve) =>
    server.listen(port, () => resolve({ server, reports, hits, close: () => server.close() })),
  );
}

if (import.meta.url === `file://${process.argv[1]}`) {
  await startSite();
  console.log(`stand-in site on http://localhost:${PORT}/ (Ctrl-C stops it)`);
}
