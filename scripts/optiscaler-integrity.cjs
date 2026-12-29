// optiscaler-integrity — SHA-256 исходников и Dist/index.js плагина eclipse-optiscaler (LF).
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { isDeepStrictEqual } = require('node:util');
const root = path.resolve(__dirname, '../eclipse-optiscaler');
// backend/main.lua поставляется отдельным файлом и в Dist/index.js не входит.
const sources = [
  'frontend/index.tsx', 'frontend/library.ts', 'frontend/tsconfig.json',
  'tsconfig.json', 'package.json', 'plugin.json',
];
const outputs = ['.millennium/Dist/index.js'];

function hashText(bytes) {
  const normalized = bytes.toString('utf8').replace(/\r\n/g, '\n');
  return crypto.createHash('sha256').update(normalized, 'utf8').digest('hex');
}

function buildManifest(base = root) {
  const hashes = (names) => Object.fromEntries(names.map((name) => [
    name, hashText(fs.readFileSync(path.join(base, name))),
  ]));
  return {
    schema: 1, algorithm: 'SHA-256', textNormalization: 'LF',
    sources: hashes(sources), outputs: hashes(outputs),
  };
}

if (require.main === module) {
  const manifest = path.join(root, '.millennium/Dist/build-integrity.json');
  const actual = buildManifest();
  if (process.argv[2] === 'write') {
    fs.writeFileSync(manifest, JSON.stringify(actual, null, 2) + '\n');
    console.log('OptiScaler Dist: записана карта SHA-256 с каноническими LF');
  } else if (process.argv[2] === 'check') {
    const expected = JSON.parse(fs.readFileSync(manifest, 'utf8'));
    if (!isDeepStrictEqual(expected, actual)) {
      throw new Error('OptiScaler Dist не соответствует исходникам. Пересоберите плагин: npm --prefix eclipse-optiscaler run build.');
    }
    console.log('OptiScaler Dist: SHA-256 исходников и bundle совпадает (LF)');
  } else {
    throw new Error('Usage: node scripts/optiscaler-integrity.cjs write|check');
  }
}

module.exports = { hashText, buildManifest };
