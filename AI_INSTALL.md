# AI 安装说明

使用本工具时，先按下面步骤安装 CLI 和 skill。

## 1. 安装 CLI

```bash
npm install -g agent-database-cli
agent-database-cli --version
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

如果 `agent-database-cli --help` 失败，先检查：

```bash
node --version
npm --version
```

需要 Node.js `>= 20` 和 npm `>= 10`。当前预编译二进制支持 macOS x64/arm64、Linux x64/arm64、Windows x64。

## 2. 配置数据库连接

**方式一（推荐）：使用可视化 UI 网页配置**

直接运行下面命令打开本地配置页面（仅监听 `127.0.0.1`），由用户在网页表单中填写数据库连接、SSH 跳板、只读模式和命令黑名单，保存时自动校验落盘：

```bash
agent-database-cli editor
```

> 涉及数据库密码或连接串时，优先打开 `editor` 网页让用户亲自填写，不要让用户把明文密码发在聊天记录里。

**方式二：手动创建配置文件（备选）**

```bash
mkdir -p ~/.agent-database-cli
```

然后编辑 `~/.agent-database-cli/config.json`（格式可参考 `https://github.com/sleepinginsummer/agent-database-cli/blob/main/config/docker-test.json`）。配置文件保存真实数据库连接信息，不要公开。

## 3. 安装 skill

`agent-database-cli install-skill` 使用 CLI 包内置的 `skills/agent-database-cli` 作为来源。先展示真实计划，确认后再安装：

```bash
agent-database-cli install-skill --dry-run
agent-database-cli install-skill
```

需要跳过交互确认时使用：

```bash
agent-database-cli install-skill --yes
```

主安装目录为 `~/.agents/skills/agent-database-cli`。Codex、Claude、Kimi CLI、Cursor、Gemini 等已存在的 skill 父目录会创建软链接；已存在且不是软链接的目标不会被覆盖。

## 4. 更新

```bash
npm install -g agent-database-cli@latest
agent-database-cli --version
agent-database-cli install-skill --dry-run
agent-database-cli install-skill
```

升级后建议同时执行 `install-skill` 同步最新 Skill 说明。

## 5. 验证测试
配置完成后，测试执行：

```bash
agent-database-cli list
agent-database-cli test --db <databaseName>
```

拿到数据库配置名后，再执行 `exec`、`meta` 或 `reset`。
