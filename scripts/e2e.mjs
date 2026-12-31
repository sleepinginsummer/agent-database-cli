import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { runLocal } from './e2e/local.mjs';
import { runLive, prepareLive } from './e2e/live.mjs';

const execute = promisify(execFile);
const [mode, name, ...extra] = process.argv.slice(2);
const live = mode === 'live';

function build() {
  // 使用 Cargo 返回的实际路径，兼容 CARGO_TARGET_DIR 和自定义编译目标。
  const output = execFileSync('cargo', [
    'build', '--frozen', '--release', '--bin', 'agent-database-cli',
    '--message-format=json-render-diagnostics',
  ], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 32 * 1024 * 1024 });
  const artifact = output.trim().split('\n').map(line => JSON.parse(line))
    .find(item => item.target?.name === 'agent-database-cli' && item.executable);
  assert.ok(artifact, 'Cargo 未返回 CLI 路径');
  return artifact.executable;
}

async function main() {
  if (extra.length || !(live ? name?.trim() : mode === 'local' && name === undefined)) {
    throw new Error(live ? '用法：npm run test:e2e:live -- <连接名>' : '用法：npm run test:e2e');
  }
  // Windows 的 dirs::home_dir() 使用系统 Known Folder，改 USERPROFILE 无法隔离命名管道。
  if (process.platform === 'win32') throw new Error('无法隔离 Windows daemon，请在 WSL 内使用 Linux 版 Node 和 Cargo');
  const bin = build();
  // macOS 的 TMPDIR 可能让 Unix socket 超过 sockaddr_un 的路径上限。
  const home = mkdtempSync('/tmp/adb-');
  const dir = join(home, '.agent-database-cli');
  const config = join(dir, 'config.json');
  const socket = join(dir, 'agent-db-v2.sock');
  const pid = join(dir, 'agent-db-v2.pid');
  const env = {
    HOME: home, AGENT_DATABASE_CLI_CONFIG: config, AGENT_DB_DAEMON_IDLE_SECS: '120',
    ...(live && { PATH: process.env.PATH, SSL_CERT_FILE: process.env.SSL_CERT_FILE, SSL_CERT_DIR: process.env.SSL_CERT_DIR }),
  };
  let interrupted;
  const interrupt = signal => { interrupted = signal; };
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, interrupt);

  async function call(args, { error, table, cleanup } = {}) {
    if (interrupted && !cleanup) throw new Error(interrupted);
    let stdout;
    try {
      ({ stdout } = await execute(bin, args, { env, timeout: live ? 90000 : 10000 }));
    } catch (failure) {
      if (error) {
        assert.equal(failure.code, 1);
        assert.equal(failure.stdout, '');
        assert.match(failure.stderr, error);
        return;
      }
      // live 不转发可能包含连接信息的诊断文本。
      throw new Error(`${args[0]} 失败 (${failure.signal ?? failure.code}) ${live ? '' : failure.stderr}`);
    }
    assert.ok(!error, `应拒绝 ${args[0]}`);
    return table ? stdout.trimEnd() : JSON.parse(stdout);
  }
  const status = () => call(['daemon', 'status'], { cleanup: true });
  let starting = false;
  try {
    mkdirSync(dir, { mode: 0o700 });
    if (live) prepareLive(config, name);
    assert.deepEqual(await status(), { running: false, connections: [] });
    starting = true;
    const started = await call(['daemon', 'start']);
    assert.deepEqual(started, { started: true, socket });
    assert.deepEqual(await call(['daemon', 'start']), { started: false, socket });
    assert.deepEqual(await status(), { running: true, connections: [] });
    console.log('通过：独立 daemon 启动、重复启动和初始状态');
    if (live) await runLive(call, name);
    else await runLocal(call, config);
  } finally {
    try {
      if (starting) {
        const active = (await status()).running;
        if (active) assert.deepEqual(await call(['daemon', 'stop'], { cleanup: true }), { stopped: true });
        for (let i = 0; i < 100 && (existsSync(socket) || existsSync(pid)); i++) await delay(100);
        assert.ok(!existsSync(socket) && !existsSync(pid), 'daemon 未按时清理 socket/pid');
        assert.deepEqual(await status(), { running: false, connections: [] });
        assert.ok(active, 'daemon 意外退出');
        console.log('通过：daemon 停机、状态和 socket/pid 清理');
      }
    } finally {
      rmSync(home, { recursive: true, force: true });
    }
  }
  if (interrupted) throw new Error(interrupted);
}

main().catch(error => {
  console.error(error.message);
  process.exitCode = 1;
});
