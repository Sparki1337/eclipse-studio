// quality — обязательный шлюз релиза: только локальные проверки.
// Независимые проверки идут пулом, cargo-шаги — последовательно из-за общего target lock.
const { spawn, spawnSync } = require('node:child_process');
const path = require('node:path');
const root = path.resolve(__dirname, '..');
const [major, minor] = process.versions.node.split('.').map(Number);
if (major < 22 || (major === 22 && minor < 12)) throw new Error('Node.js >=22.12.0 required');
const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
// Шлюз релиза не должен наследовать необязательный фильтр точечных UI-тестов.
delete process.env.ECLIPSE_TEST_FILTER;
const offline = process.env.ECLIPSE_OFFLINE === '1' ? ['--offline'] : [];

const parallelSteps = [
  ['node', ['scripts/plugin-integrity.cjs', 'check']],
  ['node', ['scripts/optiscaler-integrity.cjs', 'check']],
  ['node', ['scripts/resource-integrity.cjs', 'check']],
  ['node', ['scripts/check-deepmerge.cjs']],
  ['node', ['tests/csp.test.cjs']],
  [npm, ['--prefix', 'eclipse-manifest', 'run', 'typecheck']],
  [npm, ['test']],
  ['python', ['tests/ryuu_secret_test.py']],
];
if (process.platform === 'win32') {
  parallelSteps.push(['node', ['tests/plugin-download.cjs']]);
  parallelSteps.push(['powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', 'tests/plugin-safety.ps1']]);
  parallelSteps.push(['node', ['tests/uefi-native.cjs']]);
  parallelSteps.push(['powershell.exe', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', 'scripts/check_cloud_policy.ps1']]);
} else console.log('Фикстуры DPAPI/MSVC требуют отдельного запуска на Windows.');

const cargoSteps = [
  ['cargo', ['fmt', '--manifest-path', 'src-tauri/Cargo.toml', '--check']],
  ['cargo', ['fmt', '--manifest-path', 'tests/safety-core/Cargo.toml', '--check']],
  // Общий target с основным крейтом, чтобы не дублировать зависимости
  ['cargo', ['test', '--manifest-path', 'tests/safety-core/Cargo.toml', '--locked', ...offline], { CARGO_TARGET_DIR: path.join(root, 'src-tauri', 'target') }],
  ['cargo', ['test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib', '--locked', ...offline]],
  ['cargo', ['check', '--manifest-path', 'eclipse-hv/Cargo.toml', '--locked', ...offline]],
  ['cargo', ['clippy', '--manifest-path', 'src-tauri/Cargo.toml', '--all-targets', '--locked', ...offline, '--', '-D', 'warnings']],
];

const active = new Set();
let failed = false;
let firstFailure = 0;

function killActive() {
  for (const child of active) {
    try {
      if (process.platform === 'win32' && child.pid) {
        spawnSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
      } else {
        child.kill();
      }
    } catch (_) {}
  }
}

function runStep([command, args, extraEnv]) {
  return new Promise((resolve) => {
    if (failed) { resolve(); return; }
    // Оболочка нужна только для .cmd/.bat (npm на Windows); аргументы — фиксированные литералы.
    const child = spawn(command, args, {
      cwd: root,
      shell: command.endsWith('.cmd'),
      windowsHide: true,
      env: extraEnv ? { ...process.env, ...extraEnv } : process.env,
    });
    active.add(child);
    let output = '';
    let done = false;
    child.stdout.on('data', (chunk) => { output += chunk; });
    child.stderr.on('data', (chunk) => { output += chunk; });
    const finish = (code, error) => {
      if (done) return;
      done = true;
      active.delete(child);
      console.log(`\n=== ${command} ${args.join(' ')} ===`);
      if (output) process.stdout.write(output.endsWith('\n') ? output : `${output}\n`);
      if (error) console.error(error.message);
      if (code !== 0) {
        if (!failed) firstFailure = code || 1;
        failed = true;
        killActive();
      }
      resolve();
    };
    child.on('error', (error) => finish(1, error));
    child.on('close', (code) => finish(code ?? 1));
  });
}

async function runPool(steps, limit) {
  let index = 0;
  const workers = Array.from({ length: Math.min(limit, steps.length) }, async () => {
    while (index < steps.length && !failed) {
      const step = steps[index++];
      await runStep(step);
    }
  });
  await Promise.all(workers);
}

async function runSequential(steps) {
  for (const step of steps) {
    if (failed) break;
    await runStep(step);
  }
}

(async () => {
  await Promise.all([runPool(parallelSteps, 4), runSequential(cargoSteps)]);
  if (failed) process.exit(firstFailure || 1);
  console.log('\nQuality gate passed. This is not an antivirus certificate or a system-boot test.');
})();
