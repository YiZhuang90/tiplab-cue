import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const binary = process.argv[2] ?? join(root, 'target', 'release', process.platform === 'win32' ? 'clipper-mcp.exe' : 'clipper-mcp');
const uri = 'ui://llm-clipper/app.html';
const mime = 'text/html;profile=mcp-app';
const temp = mkdtempSync(join(tmpdir(), 'clipper-mcp-test-'));

function request(id, method, params) {
  return { jsonrpc: '2.0', ...(id === undefined ? {} : { id }), method, params };
}

function rpc(requests, override = '') {
  const run = spawnSync(binary, [], {
    input: requests.map(item => JSON.stringify(item)).join('\n') + '\n',
    encoding: 'utf8', timeout: 15_000, windowsHide: true,
    env: { ...process.env, LOCALAPPDATA: temp, APPDATA: temp, HOME: temp, XDG_RUNTIME_DIR: temp, XDG_CONFIG_HOME: temp, LLM_CLIPPER_APP_HTML: override, LLM_CLIPPER_NO_AUTO_LAUNCH: '1', LLM_CLIPPER_IPC_SUFFIX: `-test-${process.pid}` },
  });
  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stderr, '');
  const responses = run.stdout.trim().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(responses.map(response => response.id), requests.map(item => item.id).filter(id => id !== undefined));
  assert.ok(responses.every(response => response.jsonrpc === '2.0' && !response.error));
  return responses.map(response => response.result);
}

try {
  const ring = process.platform === 'darwin' ? join(temp, 'Library', 'Caches', 'llm-clipper', 'ring') : join(temp, 'llm-clipper', 'ring');
  mkdirSync(ring, { recursive: true });
  const clipId = '53306d31-ee95-4e4f-8118-06323349d19e';
  const mp4 = join(ring, `${clipId}.mp4`);
  const poster = join(ring, `${clipId}.jpg`);
  const metadata = join(ring, `${clipId}.json`);
  const now = Date.now();
  const keysPath = join(ring, `${clipId}.keys.json`);
  const clip = {
    clip_id: clipId, mp4_path: mp4, poster_path: poster, created_at_ms: now, last_accessed_at_ms: now,
    expires_at_ms: now + 1_800_000, duration_ms: 1234, width: 1280, height: 796, banner_height_px: 76, fps: 2,
    size_bytes: 4, has_audio: false, has_keystrokes: true, keystroke_count: 2, saved_path: null, clipboard_seq: null,
  };
  writeFileSync(mp4, 'test');
  writeFileSync(poster, Buffer.from([0xff, 0xd8, 0xff, 0xd9]));
  writeFileSync(keysPath, JSON.stringify({
    clip_id: clipId, started_at_ms: now, events: [],
    summary_lines: ['[00:00.2] 输入: "test"', '[00:00.8] 组合键: Ctrl+S'],
  }));
  writeFileSync(metadata, JSON.stringify(clip));

  const [init, ping, list, resource, tools, open, latest] = rpc([
    request(1, 'initialize', { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: 'test', version: '1' } }),
    request(undefined, 'notifications/initialized'),
    request(2, 'ping'),
    request(3, 'resources/list'),
    request(4, 'resources/read', { uri }),
    request(5, 'tools/list'),
    request(6, 'tools/call', { name: 'open_clipper', arguments: {} }),
    request(7, 'tools/call', { name: 'get_latest_clip' }),
  ]);
  assert.equal(init.protocolVersion, '2025-03-26');
  assert.equal(init.serverInfo.name, 'llm-clipper-mcp');
  assert.deepEqual(ping, {});
  assert.deepEqual(list.resources.map(item => [item.uri, item.mimeType]), [[uri, mime]]);
  assert.equal(resource.contents[0].mimeType, mime);
  assert.equal(resource.contents[0]._meta.ui.prefersBorder, false);
  const html = resource.contents[0].text;
  assert.equal(html, readFileSync(join(root, 'dist', 'app.html'), 'utf8'));
  assert.ok(Buffer.byteLength(html) < 1024 ** 2);
  assert.doesNotMatch(html, /<script\b[^>]*\bsrc\s*=|<link\b[^>]*\bhref\s*=\s*["'](?:https?:)?\/\//i);
  assert.equal(tools.tools.length, 10);
  const openTool = tools.tools.find(tool => tool.name === 'open_clipper');
  assert.deepEqual(openTool._meta['com.google.antigravity/ui'].entrypoints.map(entry => entry.type), ['aux_pane', 'global']);
  assert.equal(openTool._meta.ui.resourceUri, uri);
  assert.equal(tools.tools.find(tool => tool.name === 'get_latest_clip')._meta, undefined);
  assert.ok(tools.tools.filter(tool => tool.name.startsWith('app_')).every(tool => tool._meta.ui.visibility.join() === 'app'));
  assert.equal(open.structuredContent.online, false);
  assert.equal(open.structuredContent.clips[0].poster, 'data:image/jpeg;base64,/9j/2Q==');
  assert.equal(latest.structuredContent.clips[0].mp4_path, mp4);
  assert.equal(latest.structuredContent.clips[0].height, 796);
  assert.equal(latest.structuredContent.clips[0].region_height, 720);
  assert.equal(latest.structuredContent.clips[0].banner_height_px, 76);
  assert.match(latest.structuredContent.clips[0].keystrokes_summary, /Ctrl\+S/);
  assert.match(latest.content[0].text, /read_file/);
  assert.match(latest.content[0].text, /Keystrokes:/);
  const copyTool = tools.tools.find(tool => tool.name === 'app_copy_clip');
  assert.deepEqual(copyTool.inputSchema.properties.mode.enum, ['file', 'path', 'keystrokes']);
  assert.equal(readFileSync(metadata, 'utf8'), JSON.stringify(clip), 'offline access must leave the cache read-only');

  writeFileSync(metadata, JSON.stringify({ ...clip, expires_at_ms: now - 1 }));
  const [expired] = rpc([request(8, 'tools/call', { name: 'get_latest_clip' })]);
  assert.deepEqual(expired.structuredContent.clips, []);

  const override = join(temp, 'override.html');
  writeFileSync(override, '<main>development override</main>');
  const [overridden] = rpc([request(9, 'resources/read', { uri })], override);
  assert.equal(overridden.contents[0].text, '<main>development override</main>');
  console.log(`PASS: 9 stdio responses across 3 sessions; notification silent; 10 tools; ${Buffer.byteLength(html)} HTML bytes; offline clip, expiry, and override verified`);
} finally {
  rmSync(temp, { recursive: true, force: true });
}
