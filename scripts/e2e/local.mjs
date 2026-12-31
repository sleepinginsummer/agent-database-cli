import assert from 'node:assert/strict';
import { once } from 'node:events';
import { writeFileSync } from 'node:fs';
import { createServer } from 'node:net';

// 只解析本测试会发出的 RESP 数组。按字节读 bulk string，保留未收齐的帧。
function readRequest(buffer) {
  const end = buffer.indexOf('\r\n');
  if (end < 0) return;
  const count = Number(buffer.toString('ascii', 1, end));
  let offset = end + 2;
  const args = [];
  for (let i = 0; i < count; i++) {
    const header = buffer.indexOf('\r\n', offset);
    if (header < 0) return;
    const size = Number(buffer.toString('ascii', offset + 1, header));
    if (!Number.isSafeInteger(size) || size < 0 || header + size + 4 > buffer.length) return;
    args.push(buffer.toString('utf8', header + 2, header + 2 + size));
    offset = header + size + 4;
  }
  return { args, rest: buffer.subarray(offset) };
}

function redisServer(requests) {
  const server = createServer(socket => {
    let buffer = Buffer.alloc(0);
    socket.on('error', error => console.error('Redis 模拟连接异常', error.code));
    socket.on('data', chunk => {
      buffer = Buffer.concat([buffer, chunk]);
      let frame;
      while ((frame = readRequest(buffer))) {
        buffer = frame.rest;
        const [command, ...args] = frame.args;
        const verb = command?.toUpperCase();
        if (verb === 'CLIENT' && args[0]?.toUpperCase() === 'SETINFO') {
          socket.write('+OK\r\n');
          continue;
        }
        requests.push([verb, ...args]);
        if (verb === 'PING') socket.write('+PONG\r\n');
        else if (verb === 'GET' && args[0] === 'failure') socket.write('-ERR simulated failure\r\n');
        else if (verb === 'GET' && args[0] === 'missing') socket.write('$-1\r\n');
        else if (verb === 'GET' && args[0] === '中文') {
          const value = '你好，Redis';
          socket.write(`$${Buffer.byteLength(value)}\r\n${value}\r\n`);
        } else socket.write('-ERR unexpected request\r\n');
      }
    });
  });
  return server;
}

export async function runLocal(call, config) {
  assert.deepEqual((await call(['list'])).connections, []);
  writeFileSync(config, '{');
  await call(['list'], { error: /配置文件不是合法 JSON/ });
  const requests = [];
  const server = redisServer(requests);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  try {
    const db = { type: 'redis', url: `redis://127.0.0.1:${server.address().port}`, readonly: true, blacklist: ['exists'] };
    writeFileSync(config, JSON.stringify({ databases: { cache: db } }));
    assert.deepEqual((await call(['list'])).connections.map(c => c.name), ['cache']);
    await call(['test', '--db', 'unknown'], { error: /未找到数据库配置: unknown/ });
    console.log('通过：空配置、错误 JSON、连接列表、未知连接');

    const query = (command, error) => call(['exec', '--db', 'cache', '--command', command], { error });
    await query('SET key value', /只读模式拒绝/);
    await query('EXISTS key', /黑名单拒绝/);
    assert.deepEqual(requests, []);
    console.log('通过：只读和黑名单拦截，模拟端未收到命令');

    assert.deepEqual(await call(['test', '--db', 'cache']), { ok: true });
    assert.deepEqual(await query('GET 中文'), { rows: [{ result: '你好，Redis' }], rowCount: 1 });
    await query('GET failure', /simulated failure/);
    assert.deepEqual(await query('GET missing'), { rows: [{ result: null }], rowCount: 1 });
    assert.deepEqual(requests, [['PING'], ['GET', '中文'], ['GET', 'failure'], ['GET', 'missing']]);
    const { connections } = await call(['daemon', 'status']);
    assert.equal(connections.length, 1);
    const { name, type, busy, inFlight } = connections[0];
    assert.deepEqual({ name, type, busy, inFlight }, { name: 'cache', type: 'redis', busy: false, inFlight: 0 });
    assert.deepEqual(await call(['reset', '--db', 'cache']), { reset: 'cache' });
    assert.deepEqual((await call(['daemon', 'status'])).connections, []);
    console.log('通过：Redis PING、中文 GET、服务端报错后再查空值、连接状态和 reset');
  } finally {
    server.close();
  }
}
