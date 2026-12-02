// Minimal static server for the web gallery. Localhost only.
//   node tools/serve-web.mjs [port] [directory] [--base=/sub]
// Default: port 8080, directory examples/iron-gallery/web. No dependencies.
// The router puts the route in the path (/inputs?tab=code). A path without an
// extension that does not exist answers index.html (reloading and opening a
// direct link work). With --base=/sub, the gallery is served at /sub/ (the
// same directory), to check the router's base path.
// Answers .wasm with application/wasm and, when the client accepts it, uses
// the sibling .br or .gz file if it exists (to measure the transferred size).
//
// The only write is `POST /__telemetry`, where the page sends the run
// telemetry (navigator.sendBeacon on exit). It accepts only loopback
// connections, at most 5 MiB, and only an `iron-telemetry/1` JSON document;
// it writes to target/telemetry-web/iron-gallery-web-<start>-<session>.json
// (the same session overwrites its own file with the newest snapshot).
import { createServer } from 'node:http';
import { mkdir, readFile, rename, stat, unlink, writeFile } from 'node:fs/promises';
import { extname, join, normalize, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(new URL('.', import.meta.url));
const flags = process.argv.slice(2).filter((a) => a.startsWith('--'));
const positional = process.argv.slice(2).filter((a) => !a.startsWith('--'));
const root = resolve(positional[1] ?? join(here, '..', 'examples', 'iron-gallery', 'web'));
const port = Number(positional[0] ?? 8080);
const baseFlag = flags.find((f) => f.startsWith('--base='));
const base = (baseFlag ? baseFlag.slice('--base='.length) : '').replace(/\/+$/, '');
const telemetryDir = resolve(here, '..', 'target', 'telemetry-web');
const TELEMETRY_LIMIT = 5 * 1024 * 1024;
const TELEMETRY_SCHEMA = /^\s*\{\s*"schema"\s*:\s*"iron-telemetry\/1"/;
const LOOPBACK = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1']);
const types = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json',
  '.css': 'text/css; charset=utf-8',
  '.ttf': 'font/ttf',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
};

/** UTC `yyyymmdd-hhmmss` of a Unix time in milliseconds. */
function stamp(ms) {
  const d = new Date(Number.isFinite(ms) && ms > 0 ? ms : Date.now());
  const two = (n) => String(n).padStart(2, '0');
  return `${d.getUTCFullYear()}${two(d.getUTCMonth() + 1)}${two(d.getUTCDate())}-${two(d.getUTCHours())}${two(d.getUTCMinutes())}${two(d.getUTCSeconds())}`;
}

async function receiveTelemetry(request, response) {
  if (!LOOPBACK.has(request.socket.remoteAddress ?? '')) {
    response.writeHead(403).end('forbidden');
    return;
  }
  if (Number(request.headers['content-length'] ?? 0) > TELEMETRY_LIMIT) {
    response.writeHead(413).end('too large');
    request.resume();
    return;
  }
  const chunks = [];
  let size = 0;
  for await (const chunk of request) {
    size += chunk.length;
    if (size > TELEMETRY_LIMIT) {
      response.writeHead(413).end('too large');
      request.destroy();
      return;
    }
    chunks.push(chunk);
  }
  const text = Buffer.concat(chunks).toString('utf8');
  let document;
  try {
    if (!TELEMETRY_SCHEMA.test(text)) throw new Error('schema');
    document = JSON.parse(text);
  } catch {
    response.writeHead(400).end('not an iron-telemetry/1 document');
    return;
  }
  const session = document.session ?? {};
  const id = String(session.id ?? 'no-id').replace(/[^0-9a-zA-Z-]/g, '').slice(0, 40) || 'no-id';
  const name = `iron-gallery-web-${stamp(Number(session.started_unix_ms))}-${id}.json`;
  await mkdir(telemetryDir, { recursive: true });
  // The page sends on hide and on exit, almost at the same time: two direct
  // writes to the same file interleaved and left invalid JSON. Write to a
  // unique temporary file and rename it over the target (atomic swap; the last
  // one wins). Writes to the same file are queued: on Windows, two simultaneous
  // renames to the same name can fail and leave the temporary file behind.
  const target = join(telemetryDir, name);
  const temporary = `${target}.${process.pid}.${++writeCounter}.tmp`;
  const previous = pendingWrites.get(target) ?? Promise.resolve();
  const current = previous.then(async () => {
    try {
      await writeFile(temporary, JSON.stringify(document, null, 2) + '\n');
      await rename(temporary, target);
    } catch (error) {
      await unlink(temporary).catch(() => {});
      throw error;
    }
  });
  pendingWrites.set(target, current.catch(() => {}));
  try {
    await current;
  } catch (error) {
    console.error(`Web telemetry: failed to write ${name}: ${error.message}`);
    response.writeHead(500).end('write failed');
    return;
  } finally {
    if (pendingWrites.get(target) === current) pendingWrites.delete(target);
  }
  console.log(`Web telemetry written: target/telemetry-web/${name} (${size} bytes)`);
  response.writeHead(204).end();
}

let writeCounter = 0;
/** Last write in progress per destination file. */
const pendingWrites = new Map();

createServer(async (request, response) => {
  try {
    const url = new URL(request.url ?? '/', 'http://localhost');
    if (url.pathname === '/__telemetry') {
      if (request.method === 'POST') {
        await receiveTelemetry(request, response);
      } else {
        response.writeHead(405, { Allow: 'POST' }).end('method not allowed');
      }
      return;
    }
    let pathname = url.pathname;
    if (base) {
      if (pathname !== base && !pathname.startsWith(base + '/')) {
        response.writeHead(404).end('not found');
        return;
      }
      pathname = pathname.slice(base.length) || '/';
    }
    const relative = normalize(decodeURIComponent(pathname)).replace(/^([/\\])+/, '');
    let file = resolve(root, relative === '' ? 'index.html' : relative);
    if (file !== root && !file.startsWith(root + sep)) {
      response.writeHead(403).end('forbidden');
      return;
    }
    const found = await stat(file).catch(() => null);
    if (found?.isDirectory()) file = join(file, 'index.html');
    // An app route (no extension) answers the app page.
    else if (!found && extname(file) === '') file = join(root, 'index.html');
    const headers = {
      'Content-Type': types[extname(file)] ?? 'application/octet-stream',
      'Cache-Control': 'no-store',
    };
    let body;
    const accepts = String(request.headers['accept-encoding'] ?? '');
    for (const [encoding, suffix] of [['br', '.br'], ['gzip', '.gz']]) {
      if (body === undefined && accepts.includes(encoding)) {
        body = await readFile(file + suffix).catch(() => undefined);
        if (body !== undefined) headers['Content-Encoding'] = encoding;
      }
    }
    body ??= await readFile(file);
    response.writeHead(200, headers).end(body);
  } catch {
    if (!response.headersSent) response.writeHead(404).end('not found');
  }
}).listen(port, '127.0.0.1', () => {
  console.log(`Iron Gallery web: http://127.0.0.1:${port}${base}/  (root: ${root})`);
  console.log(`Web telemetry: POST /__telemetry -> ${telemetryDir}`);
});
