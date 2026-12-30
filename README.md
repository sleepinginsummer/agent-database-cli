<div align="center">

# agent-database-cli

给 AI 用的本地多数据库工具：自带可视化配置网页、Rust 原生驱动 + 连接池常驻提速、参数顺序不限、只读保护与命令黑名单。

可视化配置 UI · Rust 原生驱动 · Daemon 连接复用 · 参数顺序不限 · 只读与黑名单 · MySQL / Postgres / Redis / Oracle / MongoDB

<p>
  <img src="https://img.shields.io/badge/CLI-agent--database--cli-2ea44f" alt="CLI agent-database-cli">
  <img src="https://img.shields.io/badge/License-MITNC--1.0-red.svg" alt="License MITNC-1.0">
  <img src="https://img.shields.io/badge/Node.js-%3E%3D20-339933?logo=node.js&logoColor=white" alt="Node.js >=20">
  <img src="https://img.shields.io/badge/npm-%3E%3D10-CB3837?logo=npm&logoColor=white" alt="npm >=10">
  <img src="https://img.shields.io/badge/sys-win%2Fmac%2Flinux-0078D6" alt="sys win/mac/linux">
  <img src="https://img.shields.io/badge/release-v0.7.0-blue" alt="release v0.7.0">
</p>

[核心优势](#核心优势) · [AI 一键安装](#ai-一键安装) · [安装](#安装) · [配置](#配置) · [权限配置](#权限配置) · [编辑页面](#编辑页面) · [Oracle SQLcl](#oracle-sqlcl) · [许可证](#许可证)

中文 | [English](README_EN.md)

</div>

## 简介

平时让 AI 查表结构、跑 SQL、看 Redis key，最头疼三件事：**每种数据库客户端命令都不一样、每次查一下都要重新建连太慢、担心 AI 一不小心执行删表改库。**

`agent-database-cli` 用 Rust 把 MySQL、PostgreSQL、Redis、Oracle、MongoDB 统一封装成一套本地 CLI，专门给 AI Agent 安全、快速地查库和读元信息。

## 核心优势

| 优势维度 | 实际体验与优化效果 |
| --- | --- |
| **可视化配置编辑器 UI** | 运行 `agent-database-cli editor` 打开本地网页，按数据库类型自动展示字段、自动拆分连接串、可视化画出「本机 → SSH 跳板 → 数据库」链路，右侧带行级 diff 的 JSON 面板与按需密文显隐，改完校验再落盘。 |
| **响应速度优化** | 全量采用 **Rust 原生驱动**，并通过本地后台 **daemon 常驻复用连接池**（macOS/Linux 走 Unix Socket，Windows 走命名管道）。连续查询直接命中已建连接，响应明显更快。 |
| **AI 工具调用成功率** | 底层解析器已**解除具名参数顺序限制**（`--format`、`--db`、`--type`、`--limit` 放子命令前或后都行），配合清晰的 Skill，双模型（DeepSeek + Qwen4）首答参数正确率从 **60.0%** 提升到 **100.0%**。 |
| **安全默认兜底** | 按库粒度开启**只读模式**与**命令黑名单**，Redis 元信息采用非阻塞 `SCAN` 避免卡死线上，密码自动加密存储且永不输出明文。 |
| **一套命令管五类库** | 统一覆盖 MySQL、PostgreSQL、Redis（单机/集群）、Oracle（默认 SQLcl，可切原生驱动）和 MongoDB，一套 Skill 通用。 |

驱动配置表：

| 数据库 | `type` | 默认驱动 | 驱动切换配置 |
| --- | --- | --- | --- |
| MySQL | `mysql` | Rust 原生驱动 `mysql_async` | 暂不支持切换 |
| PostgreSQL | `postgres` | Rust 原生驱动 `tokio-postgres` | 暂不支持切换 |
| Redis 单机 | `redis` | Rust 原生驱动 `redis` | 仅配置 `url` |
| Redis 集群 | `redis` | Rust 原生驱动 `redis` | 同时配置 `url` 和 `redisCluster.nodes` |
| Oracle | `oracle` | SQLcl | 支持两种驱动：默认 SQLcl （需要自行安装）；可切换oracledb（需要 Oracle Instant Client） |
| MongoDB | `mongodb` | Rust 原生驱动 `mongodb` | 暂不支持切换；可配 `database` 指定默认库 |

## 安装

### 环境要求

- Node.js `>= 20`
- npm `>= 10`
- 系统支持 Windows / macOS / Linux
- 安装时会自动拉取对应平台的 Rust 二进制子包，当前支持 macOS x64/arm64、Linux x64/arm64、Windows x64
- 本机网络可访问目标数据库
- 如使用 Docker 集成测试，需要 Docker 和 Docker Compose
- 如 Oracle 使用 SQLcl，需要本机可运行 SQLcl 和 Java21


### AI 一键安装

```text
安装请阅读 https://github.com/sleepinginsummer/agent-database-cli/blob/main/AI_INSTALL.md，按说明安装 CLI 并添加 `SKILL.md`。
```

### 手动全局安装

```bash
npm install -g agent-database-cli
agent-database-cli --help
```

如果 npm 包安装受限，使用等价的源码安装方式：

```powershell
git clone https://github.com/sleepinginsummer/agent-database-cli.git
cd agent-database-cli
npm install
npm run build
npm link
agent-database-cli --help
```

安装/更新 Agent skill：

```bash
agent-database-cli install-skill --dry-run
agent-database-cli install-skill
```

## 参数顺序

`--format`（默认 `json`，可选 `table`）和子命令的具名参数可放在子命令前后，例如 `agent-database-cli --db demo meta --type tables --format table`。参数和值要相邻，不能重复指定。以 `-` 开头的值用 `--参数=值`，单独的 `--` 结束选项解析。

## 配置

默认配置文件：

```text
~/.agent-database-cli/config.json
```

可以通过环境变量修改配置位置：

```bash
AGENT_DATABASE_CLI_CONFIG=/path/to/config.json agent-database-cli list
```

配置文件是一个对象，`databases` 中每个 key 是一个数据库连接名。

连接列表支持分组和标签筛选，区分大小写，同时指定时取交集：

```bash
agent-database-cli list --group 生产环境
agent-database-cli list --tag 应用
agent-database-cli list --group 生产环境 --tag 应用
```

返回结果保留 `configured` 连接名数组，新增 `connections` 数组，包含 `name`、`type`、`group`、`tags`。未分类连接的 `group` 为 `null`、`tags` 为 `[]`；无匹配时两个数组均为空。

编辑页面左侧可切换「全部 / 按分组 / 按标签」，分类支持折叠；搜索可匹配连接名、类型、URL、分组和标签。表单支持输入或选择分组和标签，标签按 Enter 添加、点击 × 移除。多标签连接会出现在各个标签分类下，编辑的是同一条连接。

连接配置：

| 字段 | 适用范围 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `type` | 全部数据库 | 无 | 数据库类型，支持 `mysql`、`postgres`、`redis`、`oracle`、`mongodb` |
| `group` | 全部数据库 | 无 | 可选的单层分组名；省略或空白时显示为「未分组」 |
| `tags` | 全部数据库 | `[]` | 标签字符串数组，例如 `["应用", "上海"]`；去除首尾空格、空项和重复项，保留大小写 |
| `url` | 全部数据库 | 无 | 数据库连接 URL；Redis 单机模式直接连接该地址，Redis 集群模式下作为入口节点 URL |
| `passwordRef` | 全部数据库 | 无 | 数据库 URL 密码的本地密文引用；首次使用明文 URL 密码时自动生成 |
| `database` | MongoDB | 无 | MongoDB 默认数据库名 |
| `oracleDriver` | Oracle | `sqlcl` | Oracle 驱动：`sqlcl` 或原生驱动 |
| `sqlclPath` | Oracle SQLcl | 无 | SQLcl 可执行文件路径，仅 `oracleDriver: "sqlcl"` 时使用 |
| `javaHome` | Oracle SQLcl | 无 | SQLcl 使用的 `JAVA_HOME` |
| `redisCluster` | Redis | 无 | Redis 集群配置，配置后会使用 Redis Cluster 模式 |
| `sshTunnel` | 全部数据库 | 无 | SSH 隧道配置；单机模式转发数据库 URL 的 host/port，Redis 集群模式为每个节点分别建立本地转发 |
| `readonly` | 全部数据库 | `true` | 是否启用只读模式；仅在明确需要写入时才建议显式设为 `false` |
| `blacklist` | 全部数据库 | 无 | 命令黑名单数组，大小写不敏感 |
| `keepAliveSeconds` | 全部数据库 | `180` | 单个数据库连接空闲释放秒数 |
| `maxRows` | 全部数据库 | `10000` | 单次查询最多返回多少行，超出部分丢弃并在输出里标 `truncated: true`；显式写 `0` 表示不限制 |

PostgreSQL URL 支持 `sslmode` 参数：`disable`、`prefer`、`require`、`verify-ca`、`verify-full`。例如云数据库常用 `postgres://user:password@host:5432/app?sslmode=require`；生产环境需要校验证书时优先使用 `verify-full`。

Redis 集群配置：

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `nodes` | 无 | Redis 集群节点 URL 数组，至少配置一个，支持 `redis://` 和 `rediss://` |

Redis 集群使用规则：

| 场景 | 要求 |
| --- | --- |
| 启用集群模式 | 必须同时配置 `url` 和 `redisCluster.nodes` |
| `url` | 用作集群入口节点，建议填写任意一个稳定可达的集群节点 URL |
| `redisCluster.nodes` | 用作集群节点清单；如走 SSH 隧道，也用于为每个节点建立本地转发和地址映射 |
| 同时配置 `sshTunnel` | 程序会给每个集群节点分别建立本地端口转发，并通过地址映射接管集群节点跳转 |
| 通过 SSH 隧道访问集群 | `redisCluster.nodes` 需要覆盖客户端实际可能访问到的集群节点地址 |

Redis TLS：

- URL 使用 `rediss://` 时以 TLS 连接，证书按内置根证书校验；集群模式下 `redisCluster.nodes` 同样支持 `rediss://`
- 不支持跳过证书校验，自签证书或私有 CA 签发的证书无法通过校验
- SSH 隧道会把 host 改写为 `127.0.0.1`，证书校验使用改写后的地址，因此 `sshTunnel` 与 `rediss://` 不能组合使用，除非证书本身覆盖 `127.0.0.1`

SSH 隧道配置支持密码、私钥、密码加私钥、带通行短语的私钥认证。

| 字段 | 默认值 | 说明 |
| --- | --- | --- |
| `host` | 无 | SSH 跳板机地址 |
| `port` | `22` | SSH 端口 |
| `username` | 无 | SSH 用户名 |
| `password` | 无 | SSH 密码，可选 |
| `passwordRef` | 无 | SSH 密码的本地密文引用；首次使用明文 `password` 时自动生成 |
| `privateKeyPath` | 无 | 私钥文件路径，可选，支持 `~` |
| `privateKey` | 无 | 私钥内容，可选，和 `privateKeyPath` 二选一 |
| `passphrase` | 无 | 私钥通行短语，可选，仅配置私钥时允许使用 |
| `passphraseRef` | 无 | 私钥通行短语的本地密文引用；首次使用明文 `passphrase` 时自动生成 |
| `readyTimeout` | `10000` | SSH 连接超时时间，单位毫秒 |
| `strictHostKeyChecking` | `accept-new` | 主机密钥策略：`accept-new` 首次记录指纹、之后不一致即拒绝；`strict` 未知主机直接拒绝；`off` 不校验（不推荐） |

敏感信息会在首次使用对应连接时被动加密保存。数据库 URL 中的明文密码、`sshTunnel.password` 和 `sshTunnel.passphrase` 会写入配置目录下的 `secrets.json`，本地密钥写入 `secret.key`，并把配置中的明文字段清空或移除密码内容后写入对应 `*Ref`。后续运行只通过引用解密到内存中使用；如需修改密码，把明文字段重新填成新值，下次使用会覆盖旧密文。

威胁模型说明：`secret.key` 和 `secrets.json` 放在同一个目录、权限都是 `600`。这层加密防的是「配置文件被误提交或被分享出去」，不防「本机上的其他进程/其他用户以你的身份读取文件」——能读到这两个文件的人就能解密。需要更强隔离时，请把配置目录放在加密盘或独立用户下。

安全策略：

| 策略 | 说明 |
| --- | --- |
| 检查优先级 | 先检查黑名单，命中直接拒绝；未命中再检查只读模式 |
| 只读默认值 | 默认启用只读模式，未显式配置 `readonly` 时也会拒绝写操作 |
| 推荐用法 | 所有数据库连接默认保持只读，需要变更数据时，让 AI 先给出对应 SQL 或命令，再由你确认后执行 |
| 写入配置 | 某个连接确实需要写入时，再单独将该连接配置为 `readonly: false` |
| 只读补充拦截 | 通过 SELECT 调用带副作用的函数（`pg_terminate_backend`、`setval`、`lo_export` 等）在只读模式下同样拒绝 |

参考配置：

```json
{
  "databases": {
    "local-mysql": {
      "type": "mysql",
      "url": "mysql://user:password@localhost:3306/app",
      "readonly": true,
      "blacklist": ["drop", "truncate", "delete"],
      "keepAliveSeconds": 180
    },
    "remote-mysql": {
      "type": "mysql",
      "url": "mysql://user:password@db.internal:3306/app",
      "sshTunnel": {
        "host": "jump.example.com",
        "port": 22,
        "username": "deploy",
        "privateKeyPath": "~/.ssh/id_rsa",
        "passphrase": "key-passphrase"
      },
      "readonly": true,
      "keepAliveSeconds": 180
    },
    "redis-standalone": {
      "type": "redis",
      "url": "redis://localhost:6379",
      "readonly": false,
      "blacklist": ["flushall", "flushdb"],
      "keepAliveSeconds": 180
    },
    "redis-tls": {
      "type": "redis",
      "url": "rediss://user:password@cache.example.com:6379",
      "readonly": true,
      "blacklist": ["flushall", "flushdb"],
      "keepAliveSeconds": 180
    },
    "redis-cluster": {
      "type": "redis",
      "url": "redis://10.0.0.11:7001",
      "redisCluster": {
        "nodes": [
          "redis://10.0.0.11:7001",
          "redis://10.0.0.12:7001",
          "redis://10.0.0.13:7001"
        ]
      },
      "readonly": true,
      "blacklist": ["flushall", "flushdb"],
      "keepAliveSeconds": 180
    },
    "redis-cluster-via-ssh": {
      "type": "redis",
      "url": "redis://10.0.0.11:7001",
      "redisCluster": {
        "nodes": [
          "redis://10.0.0.11:7001",
          "redis://10.0.0.12:7001",
          "redis://10.0.0.13:7001"
        ]
      },
      "sshTunnel": {
        "host": "jump.example.com",
        "port": 22,
        "username": "deploy",
        "privateKeyPath": "~/.ssh/id_rsa"
      },
      "readonly": true,
      "blacklist": ["flushall", "flushdb"],
      "keepAliveSeconds": 180
    },
    "oracle-test": {
      "type": "oracle",
      "url": "oracle://USER:password@127.0.0.1:1521/qftest201",
      "oracleDriver": "sqlcl",
      "sqlclPath": "/opt/homebrew/Caskroom/sqlcl/26.1.0.086.1709/sqlcl/bin/sql",
      "javaHome": "/Applications/IntelliJ IDEA Ultimate.app/Contents/jbr/Contents/Home",
      "readonly": true,
      "blacklist": ["drop", "truncate", "delete", "update", "insert", "merge", "alter", "create"],
      "keepAliveSeconds": 180
    }
  }
}
```


## 权限配置

权限控制建议同时使用 `readonly` 和 `blacklist`，不要只依赖其中一个。

### 只读模式

- 默认值是 `true`
- 不配置 `readonly` 时，仍然会按只读模式处理
- 只读模式会额外拒绝存在写入语义的查询，例如 PostgreSQL `SELECT INTO` 和 MongoDB aggregate 中的 `$out`、`$merge`
- 推荐所有日常查询连接都保持默认只读
- 需要修改数据时，建议先让 AI 生成对应 SQL 或命令，再由你确认后执行
- 只有明确需要写入的专用连接，才单独配置 `readonly: false`

### 命令黑名单

- 黑名单优先级高于只读模式
- 命中黑名单后会直接拒绝，不再继续判断是否只读
- 适合拦截高危命令，避免误执行删库、删表、结构变更、批量写入、清空缓存等操作
- 建议生产库、共享测试库、线上 Redis 都配置黑名单

### 执行顺序

1. 先检查 `blacklist`
2. 命中则直接拒绝
3. 未命中再检查 `readonly`
4. `readonly` 生效时只允许读命令

### 常见高危命令

MySQL / PostgreSQL / Oracle 常见高危 SQL：

```json
["drop", "truncate", "delete", "update", "insert", "merge", "alter", "create", "replace", "grant", "revoke", "call", "copy", "load", "vacuum", "analyze"]
```

Redis 常见高危命令：

```json
["flushall", "flushdb", "del", "unlink", "set", "mset", "expire", "rename", "hset", "lpush", "rpush", "sadd", "zadd", "keys"]
```

MongoDB 常见高危命令：

```json
["insertOne", "insertMany", "updateOne", "updateMany", "replaceOne", "deleteOne", "deleteMany", "findAndModify", "findOneAndUpdate", "findOneAndDelete", "drop", "dropDatabase", "createIndex", "dropIndex", "$out", "$merge"]
```

### 推荐配置示例

生产库推荐：

```json
{
  "type": "mysql",
  "url": "mysql://user:password@prod-db:3306/app",
  "readonly": true,
  "blacklist": ["drop", "truncate", "delete", "update", "insert", "alter", "create"],
  "keepAliveSeconds": 180
}
```

允许写入的专用连接推荐：

```json
{
  "type": "postgres",
  "url": "postgres://user:password@write-db:5432/app",
  "readonly": false,
  "blacklist": ["drop", "truncate", "alter"],
  "keepAliveSeconds": 180
}
```


Oracle 保留双驱动设计：

- 不配置 `oracleDriver`：默认 SQLcl。
- `oracleDriver: "sqlcl"`：显式使用 SQLcl，适合 Oracle 11 等老库、无法安装 Instant Client 或原生驱动兼容性不稳定的环境。
- `oracleDriver: "oracle"`：显式使用 Rust Oracle 原生驱动，依赖 Oracle Instant Client / ODPI-C。
- `oracleDriver: "oracledb"`：Node 版原生驱动兼容值；Rust 版按 `oracle` 原生入口处理。

当前默认入口已切换为 Rust 原生 CLI，并通过 npm 平台子包分发 Windows、Linux、macOS 二进制；Oracle 默认 SQLcl，原生 Oracle 驱动需显式配置。

## 编辑页面

`editor` 命令会在本机启动一个编辑服务，用页面直接改配置文件：

```bash
agent-database-cli editor start              # 启动服务并打开浏览器
agent-database-cli editor start --no-open    # 只启动服务
agent-database-cli editor start --port 4599  # 指定端口，默认随机空闲端口
agent-database-cli editor status
agent-database-cli editor stop
```

启动后命令会输出页面地址 `http://127.0.0.1:<端口>/#t=<访问令牌>`。

| 项目 | 说明 |
| --- | --- |
| 监听地址 | 只监听 `127.0.0.1`，不暴露到局域网 |
| 访问令牌 | 每次启动随机生成，随 URL fragment 交给页面，`/api/*` 请求必须携带，页面不会把令牌发给其它地址 |
| 状态文件 | `~/.agent-database-cli/editor.json`，记录 pid、端口、令牌，权限收紧为 `0600` |
| 保存方式 | 先校验 JSON 结构和配置规则，通过后备份 `config.json.bak`，再写临时文件并原子替换，同时保留原文件权限 |
| 停止方式 | `editor stop` 先请求服务优雅退出，失败时按记录到的 pid 终止进程 |
| 空闲退出 | 超过 `10` 分钟没有任何操作，服务会自己退出并清理状态文件；页面在有操作时会定期打点保活，停手后不再打点 |
| 目标文件 | `${AGENT_DATABASE_CLI_CONFIG:-~/.agent-database-cli/config.json}` |

页面分三栏：左侧是连接列表，可切换「全部 / 按分组 / 按标签」；中间是当前连接的字段表单；右侧是即将写入磁盘的 JSON 面板。

在连接详情点「测试连接」，即可用当前表单测试数据库，包含未保存的改动。测试不会写入配置文件。Oracle SQLcl 请保存后使用 CLI 的 `test` 命令。

![编辑页面：按分组浏览连接，右侧 JSON 面板显示当前连接内容](docs/images/editor-overview.webp)

页面按 `type` 只展示当前数据库可用的字段，连接 URL 会自动拆出用户名、密码、主机、端口和库名，并画出本机 → SSH 跳板 → 数据库的访问路径。

![编辑页面：SSH 跳板访问路径、只读模式、命令黑名单与 JSON 面板](docs/images/editor-ssh-tunnel.webp)

右侧 JSON 面板显示即将写入磁盘的完整内容，也可以直接编辑文本，编辑结果实时校验并同步回表单：

| 面板能力 | 说明 |
| --- | --- |
| 范围切换 | `当前连接` 只显示选中的连接（键名就是连接名，可直接复制到另一份配置），`全局` 显示整份文件 |
| 行级 diff | 以磁盘内容为基准，在左侧边栏标出新增行（`+`）和修改行（`~`），保存后标记清空 |
| 密文显隐 | 输入框右侧的眼睛按需解密或切显隐，明文只用于显示 |

敏感字段的处理方式：

| 状态 | 页面表现 |
| --- | --- |
| 已有 `passwordRef` / `passphraseRef` | 默认显示为已加密；点该字段的眼睛才会按需解密（只接受当前配置里引用到的 ref），解密结果只进输入框显示，不写回表单数据和配置文件 |
| 填写明文密码 | 明文写入配置文件，下一次执行 CLI 命令时按原有逻辑加密迁移到 `secrets.json` |
| 移除凭据 | 同时清掉 URL 里的密码和对应的 `*Ref` |

页面只负责写配置文件，真正的权限控制仍然由 CLI 在执行命令时按黑名单和只读模式判断。

## 查询超时与连接复用

- `AGENT_DB_QUERY_TIMEOUT_SECS`：单次 daemon 数据库请求的响应期限，默认 `60` 秒，包含初始化、排队和查询读取；只接受正整数，无效值使用默认值。
- `AGENT_DB_DAEMON_IDLE_SECS`：daemon 无活跃请求时的退出期限，默认 `1800` 秒，每 5 秒检查一次；从接收请求到响应写完均计为活跃。只接受正整数，无效值使用默认值。单库连接的 `keepAliveSeconds` 默认仍为 `180` 秒。
- 修改环境变量后先执行 `agent-database-cli daemon stop`，下一次命令会使用新值启动 daemon。
- MySQL 同库查询通过连接池并发执行。URL 缺省 `pool_max` 时取 `max(4, 显式 pool_min)`；显式最小值、最大值和其他池设置保持有效，冲突约束报错。超时仅关闭当前查询连接。不同命令可能使用不同会话，不应依赖跨命令事务或会话变量。
- SQLcl 超时会终止子进程；Oracle 原生驱动请求 OCI 取消执行，仅在 Oracle Client ≥ 18.1 时按剩余期限设置往返超时；Client 11.2/12.1/12.2 保留外层响应期限与 OCI 取消机制。连接建立期间尚无 OCI 连接句柄，无法用该取消接口中断登录。其他驱动提供客户端响应期限，不保证服务端命令立即停止。超时不代表写操作未执行，重试前应核实数据库状态。
- `daemon status` 的 `busy`、`inFlight` 包含正在执行和排队的请求；空闲回收不会移除有活跃请求的连接。

## Oracle SQLcl

官方链接：https://www.oracle.com/database/sqldeveloper/technologies/sqlcl/

Oracle 默认使用 SQLcl，避免默认依赖 Oracle Instant Client，也更适合 Oracle 11 等老库。可以不配置 `oracleDriver`，或显式配置为 SQLcl：

```json
{
  "type": "oracle",
  "url": "oracle://USER:password@127.0.0.1:1521/qftest201",
  "oracleDriver": "sqlcl",
  "sqlclPath": "/opt/homebrew/Caskroom/sqlcl/26.1.0.086.1709/sqlcl/bin/sql",
  "javaHome": "/Applications/IntelliJ IDEA Ultimate.app/Contents/jbr/Contents/Home",
  "readonly": true,
  "blacklist": ["drop", "truncate", "delete", "update", "insert", "merge", "alter", "create"]
}
```

SQLcl 模式通过临时脚本文件传入连接信息，避免密码出现在命令行参数列表中；执行结束、失败或取消后删除脚本。安全检查仍在执行前完成，黑名单和只读模式都会生效。

## 更新

```bash
npm install -g agent-database-cli@latest
```

## 卸载和清理

```bash
npm uninstall -g agent-database-cli
npm cache clean --force
rm -rf ~/.agent-database-cli
```

## 许可证

[MITNC-1.0](LICENSE)

## 友情链接

- [LINUX DO - 新的理想型社区](https://linux.do/)
