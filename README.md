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

[核心优势](#核心优势) · [AI 一键安装](#ai-一键安装) · [手动安装](#手动全局安装) · [配置与可视化 UI](#配置) · [更新与卸载](#更新与卸载) · [许可证](#许可证)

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

### 支持的数据库与驱动

| 数据库 | `type` | 默认驱动 | 补充说明 |
| --- | --- | --- | --- |
| MySQL | `mysql` | Rust 原生 `mysql_async` | 支持连接池并发查询 |
| PostgreSQL | `postgres` | Rust 原生 `tokio-postgres` | — |
| Redis | `redis` | Rust 原生 `redis` | 支持单机与集群；元信息使用非阻塞 `SCAN` |
| Oracle | `oracle` | SQLcl | 默认无需 Instant Client；可显式切换 `oracledb` 原生驱动 |
| MongoDB | `mongodb` | Rust 原生 `mongodb` | 可配 `database` 指定默认库 |

---

## 安装

### AI 一键安装

```text
安装请阅读 https://github.com/sleepinginsummer/agent-database-cli/blob/main/AI_INSTALL.md，按说明安装 CLI 并添加 `SKILL.md`。
```

### 手动全局安装

支持 Windows / macOS / Linux（Node.js `>= 20`，安装时自动拉取对应平台的 Rust 原生二进制）：

```bash
npm install -g agent-database-cli
agent-database-cli --help
agent-database-cli install-skill
```

---

## 配置

不需要自己手搓一大段 JSON，推荐使用下面两种最省心的方式：

### 方式一：打开可视化 UI 网页配置（推荐）

运行一条命令，自动在本地浏览器打开配置编辑页面（仅监听 `127.0.0.1`）：

```bash
agent-database-cli editor
```

![编辑页面：按分组浏览连接，右侧 JSON 面板显示当前连接内容](docs/images/editor-overview.webp)

页面会按数据库类型自动切换表单、自动拆分连接串，还能直接画出「本机 → SSH 跳板 → 数据库」链路；右侧 JSON 面板支持行级 diff 预览和按需密文显隐，改完校验再落盘：

![编辑页面：SSH 跳板访问路径、只读模式、命令黑名单与 JSON 面板](docs/images/editor-ssh-tunnel.webp)

### 方式二：直接让 AI 辅助配置

安装好 Skill 后，你可以直接对 AI 说：

```text
帮我用 agent-database-cli 配置一个新数据库连接（或者打开 `agent-database-cli editor` 网页，我自己在页面里填密码和只读规则）。
```

> 涉及数据库密码或连接串时，建议让 AI 打开 `editor` 网页由你亲自填写，不要把明文密码直接发在聊天记录里。

### 手动编辑与常用命令（可选）

默认配置文件路径为 `~/.agent-database-cli/config.json`（可通过 `AGENT_DATABASE_CLI_CONFIG` 环境变量修改）。

最小示例（含只读与命令黑名单）：

```json
{
  "databases": {
    "prod_ro": {
      "type": "mysql",
      "group": "生产环境",
      "tags": ["核心库"],
      "url": "mysql://user:password@127.0.0.1:3306/app",
      "readonly": true,
      "blacklist": ["drop", "truncate", "delete", "update", "insert", "alter"]
    }
  }
}
```

**常用命令速查**（具名参数放子命令前后均可）：

```bash
agent-database-cli list                                             # 查看全部库（支持 --group / --tag）
agent-database-cli test --db prod_ro                                # 测试连接
agent-database-cli meta --db prod_ro --type tables                  # 查表 / 列 / 集合 / Redis keys（支持 --limit）
agent-database-cli exec --db prod_ro --command "SELECT 1" --format table
agent-database-cli daemon status                                    # 查看连接池常驻状态（daemon stop 可停止）
```

**安全与运行要点：**
- 密码不会以明文长期留在配置中，CLI 首次连接时会自动加密迁移到 `secrets.json`，且永不输出明文凭据。
- Oracle 默认走 SQLcl（需本机安装 SQLcl 与 Java 21），通过临时脚本传递连接信息并在执行后自动删除，不把密码暴露在命令行参数中。
- daemon 默认空闲 `1800` 秒自动退出，单库连接保活 `180` 秒，单次查询超时 `60` 秒（可通过 `AGENT_DB_QUERY_TIMEOUT_SECS` / `AGENT_DB_DAEMON_IDLE_SECS` 调整）。

---

## 开发时运行 E2E

在源码仓库根目录使用 Node.js 20+ 和 Rust 工具链。两个入口都会用 `cargo build --frozen --release` 构建当前源码，运行真实 CLI。首次使用前请备好 `Cargo.lock` 对应的依赖缓存（需要联网准备时可单独执行 `cargo fetch --locked`）。支持 macOS 和 Linux。Windows 原生版根据系统用户目录定位 daemon，无法仅靠 `HOME` 隔离，请在 WSL 内使用 Linux 版 Node 和 Cargo。

```bash
npm run test:e2e
```

每次改完可直接运行。无需 Docker 或数据库服务，只使用 Unix socket 和 `127.0.0.1` 随机端口上的 Redis 协议模拟端。测试忽略外部数据库配置，检查空配置、坏 JSON、连接列表、未知连接、MySQL 与 PostgreSQL 方言边界、只读和黑名单拦截、PING、中文和空值、服务端报错后继续查询，以及连接状态和重置。被拒绝的命令必须在建立数据库连接前失败。

```bash
npm run test:e2e:live -- "<连接名>"
```

仅在明确需要访问已有 MySQL 时运行，把占位符换成配置里的连接名。优先读取 `AGENT_DATABASE_CLI_CONFIG`，默认读取 `~/.agent-database-cli/config.json`。测试把指定连接和所需凭据复制到临时目录，在副本中强制只读，保留黑名单和 `maxRows`（需允许至少 1000 行）。建议使用只读账号。

live 只提交由常量构造的 `SELECT`，不访问业务表，不写库。检查重名列与已有后缀冲突、中文、NULL、零行 JSON 和表格表头。并发启动 4 个 CLI，分别返回 255、256、257 和 1000 行，逐行核对顺序和字段值，覆盖 256 行分批边界。

两种模式每次都在 `/tmp` 下创建短路径的独立 `HOME`，避免 macOS 的 Unix socket 路径过长。测试检查 daemon 启动、重复启动和状态，结束时即使用例失败也会尝试停止自己的 daemon，并清理本次临时目录。不会停用已有 daemon 或改写原配置。

## 更新与卸载

```bash
# 更新到最新版
npm install -g agent-database-cli@latest

# 卸载与清理
npm uninstall -g agent-database-cli
npm cache clean --force
rm -rf ~/.agent-database-cli
```

## 许可证

[MITNC-1.0](LICENSE)

## 友情链接

- [LINUX DO - 新的理想型社区](https://linux.do/)
