#!/usr/bin/env node

/**
 * Fast prebuilt static `whisper-cli` sidecar fetcher for Tauri.
 *
 * Downloads the prebuilt static binary and `SHA256SUMS.txt` from
 * `samstone86/leonardo-core` GitHub Releases, verifies SHA-256 via `node:crypto`,
 * and installs atomically to `src-tauri/binaries/whisper-cli-<target>[.exe]`.
 *
 * Usage:
 *   node scripts/fetch-whisper-sidecar.mjs [--target <triple>] [--tag <release-tag>] [--force] [--placeholder]
 */

import { createHash } from 'node:crypto';
import { createWriteStream } from 'node:fs';
import { access, chmod, mkdir, rename, rm, stat, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { Readable, Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');
const BINARIES_DIR = path.join(REPO_ROOT, 'src-tauri', 'binaries');
const RELEASE_REPO = 'samstone86/leonardo-core';
const DEFAULT_RELEASE_TAG = 'whisper-v1.9.6';

const ASSET_BY_TARGET = Object.freeze({
  'x86_64-pc-windows-msvc': 'whisper-cli-windows-x64.exe',
  'aarch64-apple-darwin': 'whisper-cli-macos-arm64',
  'x86_64-apple-darwin': 'whisper-cli-macos-x64',
});

const SUPPORTED_TARGETS = new Set([...Object.keys(ASSET_BY_TARGET), 'x86_64-unknown-linux-gnu']);

function detectHostTarget() {
  const { platform, arch } = process;
  if (platform === 'win32' && arch === 'x64') return 'x86_64-pc-windows-msvc';
  if (platform === 'darwin' && arch === 'arm64') return 'aarch64-apple-darwin';
  if (platform === 'darwin' && arch === 'x64') return 'x86_64-apple-darwin';
  if (platform === 'linux' && arch === 'x64') return 'x86_64-unknown-linux-gnu';
  throw new Error(
    `Unsupported host platform/architecture: ${platform}/${arch}. Pass --target <triple> explicitly.`,
  );
}

function printUsage() {
  console.log(`Usage: node scripts/fetch-whisper-sidecar.mjs [options]

Options:
  --target <triple>  Target triple (${Array.from(SUPPORTED_TARGETS).join(', ')})
  --tag <tag>        leonardo-core release tag (default: ${DEFAULT_RELEASE_TAG})
  --force            Overwrite an existing sidecar binary or placeholder
  --placeholder      Create a non-functional placeholder file for CI Rust checks
  -h, --help         Show this help message

Environment variables:
  WHISPER_RELEASE_TAG  Override default release tag when --tag is omitted`);
}

function parseArgs(argv) {
  let target = '';
  let tag = process.env.WHISPER_RELEASE_TAG || DEFAULT_RELEASE_TAG;
  let force = false;
  let placeholder = false;
  let help = false;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      help = true;
    } else if (arg === '--force') {
      force = true;
    } else if (arg === '--placeholder') {
      placeholder = true;
    } else if (arg === '--target' || arg === '--tag') {
      const next = argv[i + 1];
      if (!next || next.startsWith('-')) {
        throw new Error(`Missing value for ${arg}.`);
      }
      if (arg === '--target') target = next;
      else tag = next;
      i += 1;
    } else if (arg.startsWith('--target=')) {
      target = arg.slice('--target='.length);
      if (!target) throw new Error('Missing value for --target=.');
    } else if (arg.startsWith('--tag=')) {
      tag = arg.slice('--tag='.length);
      if (!tag) throw new Error('Missing value for --tag=.');
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }

  if (help) {
    return { target, tag, force, placeholder, help };
  }

  const resolvedTarget = target || detectHostTarget();
  if (!SUPPORTED_TARGETS.has(resolvedTarget)) {
    throw new Error(
      `Unsupported target triple "${resolvedTarget}". Supported targets: ${Array.from(SUPPORTED_TARGETS).join(', ')}.`,
    );
  }
  return { target: resolvedTarget, tag, force, placeholder, help };
}

async function fileExists(filePath) {
  try {
    await access(filePath);
    return true;
  } catch (error) {
    if (error && typeof error === 'object' && 'code' in error && error.code === 'ENOENT') {
      return false;
    }
    throw error;
  }
}

async function fetchExpectedSha256(baseUrl, assetName) {
  const checksumUrl = `${baseUrl}/SHA256SUMS.txt`;
  const response = await fetch(checksumUrl, {
    redirect: 'follow',
    headers: { 'User-Agent': 'leonardo-storyforge-whisper-fetcher' },
  });
  if (!response.ok) {
    throw new Error(
      `Failed to fetch checksums (${response.status} ${response.statusText}) from ${checksumUrl}`,
    );
  }
  const text = await response.text();
  for (const line of text.split(/\r?\n/)) {
    const match = line.trim().match(/^([a-f0-9]{64})\s+\*?(.+)$/i);
    if (match && match[2].trim() === assetName) {
      return match[1].toLowerCase();
    }
  }
  throw new Error(`No SHA-256 entry found for "${assetName}" in ${checksumUrl}`);
}

async function writePlaceholder(outputPath, isWindows, force) {
  await mkdir(BINARIES_DIR, { recursive: true });
  if ((await fileExists(outputPath)) && !force) {
    throw new Error(
      `Refusing to overwrite existing sidecar file: ${path.relative(REPO_ROOT, outputPath)}. Pass --force to overwrite.`,
    );
  }
  const content = isWindows
    ? '@echo off\r\necho Placeholder whisper-cli sidecar for CI Rust check only. 1>&2\r\nexit /b 1\r\n'
    : '#!/usr/bin/env sh\necho "Placeholder whisper-cli sidecar for CI Rust check only." >&2\nexit 1\n';
  await writeFile(outputPath, content, 'utf8');
  if (!isWindows) {
    await chmod(outputPath, 0o755);
  }
  console.warn(
    `WARNING: Created non-functional placeholder whisper-cli sidecar: ${path.relative(REPO_ROOT, outputPath)}`,
  );
}

async function downloadAndVerify(target, tag, outputPath, isWindows) {
  const assetName = ASSET_BY_TARGET[target];
  if (!assetName) {
    throw new Error(
      `No prebuilt whisper-cli binary published for target "${target}" (use --placeholder for CI checks).`,
    );
  }

  const baseUrl = `https://github.com/${RELEASE_REPO}/releases/download/${tag}`;
  const expectedHash = await fetchExpectedSha256(baseUrl, assetName);
  const downloadUrl = `${baseUrl}/${assetName}`;

  console.log(`Downloading ${downloadUrl}...`);
  const response = await fetch(downloadUrl, {
    redirect: 'follow',
    headers: { 'User-Agent': 'leonardo-storyforge-whisper-fetcher' },
  });
  if (!response.ok || !response.body) {
    throw new Error(
      `Download failed (${response.status} ${response.statusText}) for ${downloadUrl}`,
    );
  }

  await mkdir(BINARIES_DIR, { recursive: true });
  const tempPath = `${outputPath}.tmp-${process.pid}-${Date.now()}`;
  const hash = createHash('sha256');
  const hasher = new Transform({
    transform(chunk, _encoding, callback) {
      hash.update(chunk);
      callback(null, chunk);
    },
  });

  try {
    await pipeline(Readable.fromWeb(response.body), hasher, createWriteStream(tempPath));
    const actualHash = hash.digest('hex');
    if (actualHash !== expectedHash) {
      throw new Error(
        `SHA-256 mismatch for ${assetName}: expected ${expectedHash}, got ${actualHash}`,
      );
    }
    if (!isWindows) {
      await chmod(tempPath, 0o755);
    }
    await rename(tempPath, outputPath);
  } catch (error) {
    await rm(tempPath, { force: true });
    throw error;
  }

  const info = await stat(outputPath);
  const sizeMb = (info.size / (1024 * 1024)).toFixed(2);
  console.log(
    `Installed ${path.relative(REPO_ROOT, outputPath)} (${sizeMb} MB, sha256=${expectedHash.slice(0, 12)}...)`,
  );
}

async function main() {
  const options = parseArgs(process.argv.slice(2));
  if (options.help) {
    printUsage();
    return;
  }

  const isWindows = options.target.includes('-windows-');
  const ext = isWindows ? '.exe' : '';
  const outputPath = path.join(BINARIES_DIR, `whisper-cli-${options.target}${ext}`);

  if (options.placeholder) {
    await writePlaceholder(outputPath, isWindows, options.force);
    return;
  }

  if ((await fileExists(outputPath)) && !options.force) {
    console.log(
      `whisper-cli sidecar for "${options.target}" already exists at ${path.relative(REPO_ROOT, outputPath)} (pass --force to re-download).`,
    );
    return;
  }

  await downloadAndVerify(options.target, options.tag, outputPath, isWindows);
}

main().catch((error) => {
  const message = error instanceof Error ? error.message : String(error);
  console.error(`Error: ${message}`);
  process.exitCode = 1;
});
