import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'win32') {
  console.log(`SKIP: launcher test targets Windows x64 (detected ${process.platform})`);
  process.exit(0);
}

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const binary = process.argv[2] ?? join(root, 'target', 'release', 'clipper-mcp.exe');
const temp = mkdtempSync(join(tmpdir(), 'cue-launcher-test-'));

try {
  const fakePluginRoot = join(temp, 'plugin');
  const dataRoot = join(temp, 'data');
  mkdirSync(join(fakePluginRoot, 'bin'), { recursive: true });
  mkdirSync(join(fakePluginRoot, 'scripts'), { recursive: true });
  mkdirSync(dataRoot, { recursive: true });

  copyFileSync(join(root, 'scripts', 'mcp-launcher.mjs'), join(fakePluginRoot, 'scripts', 'mcp-launcher.mjs'));
  copyFileSync(join(root, 'plugin.json'), join(fakePluginRoot, 'plugin.json'));
  copyFileSync(binary, join(fakePluginRoot, 'bin', 'clipper-mcp.exe'));

  const requests = [
    { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-03-26', capabilities: {}, clientInfo: { name: 'launcher-test', version: '1' } } },
    { jsonrpc: '2.0', method: 'notifications/initialized' },
    { jsonrpc: '2.0', id: 2, method: 'ping' },
    { jsonrpc: '2.0', id: 3, method: 'tools/list' },
  ];

  const run = spawnSync(process.execPath, [join(fakePluginRoot, 'scripts', 'mcp-launcher.mjs')], {
    input: requests.map((item) => JSON.stringify(item)).join('\n') + '\n',
    encoding: 'utf8',
    timeout: 15_000,
    windowsHide: true,
    env: {
      ...process.env,
      LOCALAPPDATA: dataRoot,
      APPDATA: dataRoot,
      HOME: dataRoot,
      LLM_CLIPPER_APP_HTML: join(root, 'dist', 'app.html'),
      LLM_CLIPPER_NO_AUTO_LAUNCH: '1',
      LLM_CLIPPER_IPC_SUFFIX: `-launcher-test-${process.pid}`,
    },
  });

  assert.ifError(run.error);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stderr, '');
  const responses = run.stdout.trim().split('\n').map((line) => JSON.parse(line));
  assert.deepEqual(responses.map((r) => r.id), [1, 2, 3]);
  assert.ok(responses.every((r) => r.jsonrpc === '2.0' && !r.error));
  assert.equal(responses[0].result.protocolVersion, '2025-03-26');
  assert.deepEqual(responses[1].result, {});
  assert.equal(responses[2].result.tools.length, 10);
  console.log(`PASS: mcp-launcher.mjs bridged stdio cleanly (${responses[2].result.tools.length} tools)`);
} finally {
  rmSync(temp, { recursive: true, force: true, maxRetries: 15, retryDelay: 50 });
}
