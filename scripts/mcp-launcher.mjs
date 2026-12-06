import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { cp, mkdir, mkdtemp, rm, rename, writeFile } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = 'YiZhuang90/tiplab-cue';
const ZIP_NAME = 'cue-windows-x64.zip';
const DEFAULT_VERSION = '0.2.3';
const FETCH_TIMEOUT_MS = 120_000;

const pluginRoot = dirname(dirname(fileURLToPath(import.meta.url)));

function logStderr(message) {
  process.stderr.write(`[cue-launcher] ${message}\n`);
}

if (process.platform !== 'win32') {
  logStderr(
    `Cue currently supports Windows x64 only (detected: ${process.platform}/${process.arch}). See https://cue.tiplab.org for roadmap and macOS status.`
  );
  process.exit(1);
}

function readPluginVersion() {
  const manifestPath = join(pluginRoot, 'plugin.json');
  if (!existsSync(manifestPath)) {
    return DEFAULT_VERSION;
  }
  try {
    const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
    if (typeof manifest?.version === 'string' && manifest.version.trim()) {
      return manifest.version.trim().replace(/^v/, '');
    }
  } catch (err) {
    logStderr(`Warning: failed to read plugin.json version, falling back to ${DEFAULT_VERSION}: ${err.message}`);
  }
  return DEFAULT_VERSION;
}

function parseExpectedHash(sumsText, fileName) {
  for (const line of sumsText.split(/\r?\n/)) {
    const match = /^\s*([a-fA-F0-9]{64})\s+\*?(.+?)\s*$/.exec(line);
    if (match && match[2].trim() === fileName) {
      return match[1].toLowerCase();
    }
  }
  return null;
}

async function fetchBuffer(url) {
  const response = await fetch(url, {
    redirect: 'follow',
    signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
    headers: { 'User-Agent': 'cue-mcp-launcher' },
  });
  if (!response.ok) {
    throw new Error(`HTTP ${response.status} ${response.statusText} for ${url}`);
  }
  return Buffer.from(await response.arrayBuffer());
}

function escapePsSingleQuotes(value) {
  return value.replace(/'/g, "''");
}

function extractZip(zipPath, extractDir) {
  const tarResult = spawnSync('tar.exe', ['-xf', zipPath, '-C', extractDir], {
    windowsHide: true,
    encoding: 'utf8',
  });
  if (!tarResult.error && tarResult.status === 0) {
    return;
  }

  const psCommand = `Expand-Archive -LiteralPath '${escapePsSingleQuotes(zipPath)}' -DestinationPath '${escapePsSingleQuotes(extractDir)}' -Force`;
  const psResult = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-Command', psCommand],
    {
      windowsHide: true,
      encoding: 'utf8',
    }
  );
  if (psResult.error || psResult.status !== 0) {
    const tarReason = tarResult.error ? tarResult.error.message : `exit ${tarResult.status}: ${tarResult.stderr?.trim()}`;
    const psReason = psResult.error ? psResult.error.message : `exit ${psResult.status}: ${psResult.stderr?.trim()}`;
    throw new Error(`Failed to extract ${ZIP_NAME} (tar.exe: ${tarReason}; PowerShell: ${psReason})`);
  }
}

async function ensureMcpBinary(version) {
  const localBin = join(pluginRoot, 'bin', 'clipper-mcp.exe');
  if (existsSync(localBin)) {
    return localBin;
  }

  const cacheRoot = process.env.PLUGIN_DATA || join(process.env.LOCALAPPDATA || homedir(), 'llm-clipper');
  const cachedDir = join(cacheRoot, 'bin', `v${version}`);
  const cachedBin = join(cachedDir, 'clipper-mcp.exe');
  if (existsSync(cachedBin)) {
    return cachedBin;
  }

  const tagBase = `https://github.com/${REPO}/releases/download/v${version}`;
  const staging = await mkdtemp(join(tmpdir(), 'cue-bin-'));
  try {
    const sumsUrl = `${tagBase}/SHA256SUMS.txt`;
    const zipUrl = `${tagBase}/${ZIP_NAME}`;
    logStderr(`Downloading prebuilt Cue v${version} binaries from ${zipUrl} ...`);

    const [sumsBuffer, zipBuffer] = await Promise.all([
      fetchBuffer(sumsUrl),
      fetchBuffer(zipUrl),
    ]);

    const expected = parseExpectedHash(sumsBuffer.toString('utf8'), ZIP_NAME);
    if (!expected) {
      throw new Error(`SHA256SUMS.txt does not contain an entry for ${ZIP_NAME}.`);
    }

    const actual = createHash('sha256').update(zipBuffer).digest('hex').toLowerCase();
    if (actual !== expected) {
      throw new Error(`Checksum mismatch for ${ZIP_NAME}: expected ${expected}, got ${actual}.`);
    }

    const zipPath = join(staging, ZIP_NAME);
    const extractDir = join(staging, 'extracted');
    await writeFile(zipPath, zipBuffer);
    await mkdir(extractDir, { recursive: true });
    extractZip(zipPath, extractDir);

    if (!existsSync(join(extractDir, 'clipper-mcp.exe'))) {
      throw new Error(`Archive ${ZIP_NAME} did not contain clipper-mcp.exe.`);
    }

    const parentBin = dirname(cachedDir);
    await mkdir(parentBin, { recursive: true });
    const tempTarget = `${cachedDir}.tmp.${randomUUID().replace(/-/g, '')}`;
    try {
      await cp(extractDir, tempTarget, { recursive: true, force: true });
      if (existsSync(cachedDir)) {
        await rm(cachedDir, { recursive: true, force: true }).catch(() => {});
      }
      try {
        await rename(tempTarget, cachedDir);
      } catch (err) {
        if (existsSync(cachedBin)) {
          await rm(tempTarget, { recursive: true, force: true }).catch(() => {});
        } else {
          throw err;
        }
      }
    } catch (err) {
      await rm(tempTarget, { recursive: true, force: true }).catch(() => {});
      throw err;
    }

    logStderr(`Installed prebuilt binaries to ${cachedDir}`);
    return cachedBin;
  } finally {
    await rm(staging, { recursive: true, force: true }).catch(() => {});
  }
}

async function main() {
  const version = readPluginVersion();
  const mcpExe = await ensureMcpBinary(version);

  const child = spawn(mcpExe, [], {
    stdio: 'inherit',
    windowsHide: true,
  });

  const forwardSignal = (signal) => {
    if (!child.killed) {
      try {
        child.kill(signal);
      } catch {
        // Ignore if already exited.
      }
    }
  };
  process.on('SIGINT', () => forwardSignal('SIGINT'));
  process.on('SIGTERM', () => forwardSignal('SIGTERM'));

  await new Promise((resolve) => {
    child.on('error', (err) => {
      logStderr(`Failed to launch ${mcpExe}: ${err.message}`);
      process.exitCode = 1;
      resolve();
    });
    child.on('exit', (code, signal) => {
      if (typeof code === 'number') {
        process.exitCode = code;
      } else if (signal) {
        process.exitCode = 1;
      }
      resolve();
    });
  });
}

main().catch((err) => {
  logStderr(err?.stack || err?.message || String(err));
  process.exit(1);
});
