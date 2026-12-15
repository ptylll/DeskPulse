import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/**
 * 生成更新清单 latest.json。
 *
 * 两种模式，由环境变量决定：
 *
 * - 提供 `TAURI_SIGNING_PRIVATE_KEY`（或 `TAURI_SIGNING_PRIVATE_KEY_PATH`）时：先给每个安装包签名，
 *   再读回 `.sig` 组清单。本机手动发布用这个模式。
 * - 都没有时：要求每个安装包旁边已经有 `.sig`。发布构建开了
 *   `bundle.createUpdaterArtifacts`，CI 在 `tauri build` 阶段就用仓库密钥签好了，
 *   这一步只负责拼清单。签名不再依赖哪台机器，任何一台机器（或 CI）都能走这条路。
 *
 * 用法：node scripts/prepare-update-release.mjs <release-assets> [notes-file]
 */

const [directory, notesFile] = process.argv.slice(2);
if (!directory) {
  console.error('Usage: npm run updater:manifest -- <release-assets> [notes-file]');
  process.exit(1);
}

const cli = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
const { version } = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
const notes = notesFile ? readFileSync(notesFile, 'utf8').trim() : '';
const releaseUrl = `https://github.com/ptylll/DeskPulse/releases/download/v${version}/`;
const assets = [
  ['DeskPulse.app.tar.gz', 'darwin-aarch64', 'darwin-x86_64'],
  [`DeskPulse_${version}_x64-setup.exe`, 'windows-x86_64'],
  [`DeskPulse_${version}_arm64-setup.exe`, 'windows-aarch64'],
];

const signingKey = process.env.TAURI_SIGNING_PRIVATE_KEY_PATH || process.env.TAURI_SIGNING_PRIVATE_KEY;
const assetDirectory = resolve(directory);
for (const [filename] of assets) {
  const path = join(assetDirectory, filename);
  if (!existsSync(path) || !statSync(path).isFile()) {
    throw new Error(`Missing updater package: ${path}`);
  }
}

const platforms = {};
for (const [filename, ...targets] of assets) {
  const path = join(assetDirectory, filename);
  const signaturePath = `${path}.sig`;
  if (signingKey) {
    const result = spawnSync(process.execPath, [cli, 'signer', 'sign', '--app-version', version, path], { stdio: 'inherit' });
    if (result.error) throw result.error;
    if (result.status !== 0) throw new Error(`Unable to sign ${filename}`);
  } else if (!existsSync(signaturePath)) {
    throw new Error(
      `Missing signature for ${filename}. Set TAURI_SIGNING_PRIVATE_KEY or build with createUpdaterArtifacts enabled.`,
    );
  }
  const signature = readFileSync(signaturePath, 'utf8').trim();
  if (!signature) throw new Error(`Empty signature for ${filename}`);
  for (const target of targets) {
    platforms[target] = { signature, url: new URL(filename, releaseUrl).href };
  }
}

const manifest = { version, notes, platforms };
const manifestPath = join(assetDirectory, 'latest.json');
writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`Wrote ${manifestPath} for v${version} (${Object.keys(platforms).length} platforms).`);