<div align="center">

# agent-database-cli

A fast, safe multi-database CLI built for AI agents — with a local visual config editor, native Rust drivers + persistent daemon pooling, flexible flag order, read-only guardrails, and command blocklists.

Visual Config UI · Native Rust Drivers · Persistent Daemon Pool · Flexible Flag Order · Read-only & Blocklists · MySQL / Postgres / Redis / Oracle / MongoDB

<p>
  <img src="https://img.shields.io/badge/CLI-agent--database--cli-2ea44f" alt="CLI agent-database-cli">
  <img src="https://img.shields.io/badge/License-MITNC--1.0-red.svg" alt="License MITNC-1.0">
  <img src="https://img.shields.io/badge/Node.js-%3E%3D20-339933?logo=node.js&logoColor=white" alt="Node.js >=20">
  <img src="https://img.shields.io/badge/npm-%3E%3D10-CB3837?logo=npm&logoColor=white" alt="npm >=10">
  <img src="https://img.shields.io/badge/sys-win%2Fmac%2Flinux-0078D6" alt="sys win/mac/linux">
  <img src="https://img.shields.io/badge/release-v0.7.0-blue" alt="release v0.7.0">
</p>

[Key Highlights](#key-highlights) · [AI One-Click Install](#ai-one-click-installation) · [Manual Install](#manual-global-install) · [Configuration & Web UI](#configuration) · [Update & Uninstall](#update--uninstall) · [License](#license)

[中文](README.md) | English

</div>

## Introduction

Letting AI agents inspect schemas, run SQL, or check Redis keys usually runs into three headaches: **every database has its own CLI syntax, reconnecting on every query is slow, and a single accidental write command can hurt production.**

`agent-database-cli` wraps MySQL, PostgreSQL, Redis, Oracle, and MongoDB in one native Rust CLI built for fast, predictable, and safe database work by AI agents.

## Key Highlights

| Highlight | What You Actually Get |
| --- | --- |
| **Visual Config Editor UI** | Run `agent-database-cli editor` to manage databases in a local web UI: auto-parses URLs, draws the `Local → SSH Tunnel → Database` path, shows live line-level JSON diffs with on-demand secret reveal, and validates before saving. |
| **Fast Response Speed** | Powered by **native Rust drivers** and a local background **daemon with persistent connection pooling** (Unix sockets on macOS/Linux, named pipes on Windows) — no repeated handshakes between queries. |
| **100% Tool-Call Success Rate** | Named flags work in **any position** before or after subcommands (`--format`, `--db`, `--type`, `--limit`). In dual-model benchmarks (DeepSeek + Qwen4), first-turn argument accuracy jumped from **60.0%** to **100.0%**. |
| **Safety Built In** | Per-database **read-only mode** and **command blocklists**, non-blocking `SCAN` for Redis keys metadata, and encrypted local credentials that never print in plaintext. |
| **Five Databases, One CLI** | Unified interface across MySQL, PostgreSQL, Redis (standalone/cluster), Oracle (SQLcl default or native driver), and MongoDB. |

### Supported Databases & Drivers

| Database | `type` | Default Driver | Notes |
| --- | --- | --- | --- |
| MySQL | `mysql` | Native Rust `mysql_async` | Concurrent pooled queries |
| PostgreSQL | `postgres` | Native Rust `tokio-postgres` | — |
| Redis | `redis` | Native Rust `redis` | Standalone & cluster; non-blocking `SCAN` for keys metadata |
| Oracle | `oracle` | SQLcl | Works without Instant Client; optional native `oracledb` driver |
| MongoDB | `mongodb` | Native Rust `mongodb` | Optional `database` default |

---

## Installation

### AI One-Click Installation

```text
Please read https://github.com/sleepinginsummer/agent-database-cli/blob/main/AI_INSTALL.md, follow the instructions to install the CLI, and add `SKILL.md`.
```

### Manual Global Install

Supports Windows / macOS / Linux (Node.js `>= 20`; automatically installs the prebuilt Rust binary for your platform):

```bash
npm install -g agent-database-cli
agent-database-cli --help
agent-database-cli install-skill
```

---

## Configuration

No need to hand-craft large JSON files — choose whichever setup flow is easiest:

### Option 1: Open the Visual Web UI (Recommended)

Run one command to open the local config editor in your browser (listens on `127.0.0.1` only):

```bash
agent-database-cli editor
```

![Editor overview: browse connections by group with live JSON preview](docs/images/editor-overview.webp)

The form adapts to each database type, parses connection URLs automatically, visualizes the `Local → SSH Tunnel → Database` path, and validates live JSON diffs before writing to disk:

![Editor SSH tunnel path, read-only mode, blocklist, and JSON panel](docs/images/editor-ssh-tunnel.webp)

### Option 2: Ask Your AI to Configure It

Once `SKILL.md` is installed, just tell your agent:

```text
Help me add a database connection in agent-database-cli (or open `agent-database-cli editor` so I can enter the credentials and read-only rules in the web UI).
```

> For database passwords or connection strings, prefer entering them in the `editor` web UI instead of pasting plaintext secrets into chat.

### Manual Editing & Quick Commands (Optional)

Default config path: `~/.agent-database-cli/config.json` (override with `AGENT_DATABASE_CLI_CONFIG`).

Minimal example (with read-only mode and blocklist):

```json
{
  "databases": {
    "prod_ro": {
      "type": "mysql",
      "group": "production",
      "tags": ["core"],
      "url": "mysql://user:password@127.0.0.1:3306/app",
      "readonly": true,
      "blacklist": ["drop", "truncate", "delete", "update", "insert", "alter"]
    }
  }
}
```

**Quick commands** (named flags work before or after subcommands):

```bash
agent-database-cli list                                             # List connections (--group / --tag)
agent-database-cli test --db prod_ro                                # Test connection
agent-database-cli meta --db prod_ro --type tables                  # Inspect tables / columns / keys (--limit)
agent-database-cli exec --db prod_ro --command "SELECT 1" --format table
agent-database-cli daemon status                                    # Inspect daemon pool (daemon stop to stop)
```

**Security & runtime notes:**
- Plaintext passwords are automatically encrypted into `secrets.json` on first use and are never printed in output.
- Oracle defaults to SQLcl (requires SQLcl + Java 21) and passes credentials via temporary scripts deleted after execution.
- Daemon exits after `1800` idle seconds by default; per-DB keep-alive is `180s` and query deadline is `60s` (`AGENT_DB_QUERY_TIMEOUT_SECS` / `AGENT_DB_DAEMON_IDLE_SECS`).

---

## Update & Uninstall

```bash
# Update to latest
npm install -g agent-database-cli@latest

# Uninstall & clean up
npm uninstall -g agent-database-cli
npm cache clean --force
rm -rf ~/.agent-database-cli
```

## License

[MITNC-1.0](LICENSE)

## Friendly Links

- [LINUX DO - A New Ideal Community](https://linux.do/)
