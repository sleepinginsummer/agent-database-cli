import assert from 'node:assert/strict';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch (error) {
    throw new Error(`无法读取配置 ${path} (${error.code ?? 'JSON 格式错误'})`);
  }
}

// CLI 加载配置可能就地迁移明文密码。只允许它打开本次创建的副本。
export function prepareLive(config, name) {
  const runtime = join(homedir(), '.agent-database-cli');
  const source = process.env.AGENT_DATABASE_CLI_CONFIG ?? join(runtime, 'config.json');
  const { databases } = readJson(source);
  if (!databases || !Object.hasOwn(databases, name) || databases[name]?.type !== 'mysql') {
    throw new Error('请指定已有的 MySQL 连接名');
  }
  const db = databases[name];
  const ssh = db.sshTunnel;
  const refs = [db.passwordRef, ssh?.passwordRef, ssh?.passphraseRef].filter(Boolean);
  const save = (file, contents) => writeFileSync(join(dirname(config), file), contents, { mode: 0o600 });
  if (refs.length) {
    const { version, items } = readJson(join(dirname(source), 'secrets.json'));
    const selected = refs.map(ref => {
      if (!Object.hasOwn(items, ref)) throw new Error('缺少连接引用的密文');
      return [ref, items[ref]];
    });
    save('secrets.json', JSON.stringify({ version, items: Object.fromEntries(selected) }));
    save('secret.key', readFileSync(join(dirname(source), 'secret.key')));
  }
  if (ssh) {
    const hosts = join(runtime, 'known_hosts.json');
    if (existsSync(hosts)) save('known_hosts.json', readFileSync(hosts));
    if (ssh.privateKeyPath?.startsWith('~/')) ssh.privateKeyPath = join(homedir(), ssh.privateKeyPath.slice(2));
  }
  db.readonly = true;
  save('config.json', JSON.stringify({ databases: { [name]: db } }));
}

function check(result, fields, rows) {
  assert.deepEqual(result.fields, fields);
  assert.equal(result.rowCount, rows.length);
  assert.ok(!result.truncated, '结果被截断，请检查连接的 maxRows');
  assert.deepEqual(result.rows, rows);
}

export async function runLive(call, name) {
  // 连接名只作为 CLI 参数。SQL 只由下方常量生成，不接受用户传入的 SQL 或表名。
  const query = (sql, table = false) => call([
    'exec', `--db=${name}`, '--command', sql, '--format', table ? 'table' : 'json',
  ], { table });
  check(await query("SELECT '甲' AS x, '乙' AS x, '丙' AS x_2, NULL AS `中文`"),
    ['x', 'x_3', 'x_2', '中文'], [{ x: '甲', x_3: '乙', x_2: '丙', 中文: null }]);
  const empty = "SELECT '空' AS `列`, '值' AS x WHERE 1 = 0";
  check(await query(empty), ['列', 'x'], []);
  assert.equal(await query(empty, true), '列  x\n--  -');
  console.log('通过：字段重名与后缀冲突、中文、NULL、零行 JSON 和表格表头');

  // 三组常量笛卡尔积，兼容没有递归 CTE 的 MySQL。显式排序才能逐行检查跨批边界。
  const digits = Array.from({ length: 10 }, (_, i) => `SELECT '${i}' AS d`).join(' UNION ALL ');
  async function batch(count) {
    const sql = `SELECT CONCAT(a.d, b.d, c.d) AS seq, '批次${count}' AS label
      FROM (${digits}) a CROSS JOIN (${digits}) b CROSS JOIN (${digits}) c
      ORDER BY seq LIMIT ${count}`;
    const rows = Array.from({ length: count }, (_, i) => ({ seq: String(i).padStart(3, '0'), label: `批次${count}` }));
    check(await query(sql), ['seq', 'label'], rows);
    console.log(`通过：${count} 行顺序和全部字段值`);
  }
  // 等所有子进程结束再停 daemon，避免首个失败打断其他请求。
  const results = await Promise.allSettled([255, 256, 257, 1000].map(batch));
  const failed = results.find(result => result.status === 'rejected');
  if (failed) throw failed.reason;
  console.log('通过：4 个并发 CLI 查询结果互不混淆');
}
