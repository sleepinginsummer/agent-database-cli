#!/usr/bin/env node
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { constants } from "node:os";

const signals = constants.signals;

const packageByPlatform = {
  "darwin-arm64": "@agent-database-cli/darwin-arm64",
  "darwin-x64": "@agent-database-cli/darwin-x64",
  "linux-x64": "@agent-database-cli/linux-x64",
  "linux-arm64": "@agent-database-cli/linux-arm64",
  "win32-x64": "@agent-database-cli/win32-x64"
};

const key = `${process.platform}-${process.arch}`;
const packageName = packageByPlatform[key];
if (!packageName) {
  console.error(`agent-database-cli 暂不支持当前平台: ${key}`);
  process.exit(1);
}

const currentDir = dirname(fileURLToPath(import.meta.url));
const executableName = process.platform === "win32" ? "agent-database-cli.exe" : "agent-database-cli";
const packageRoot = join(currentDir, "..");
const installRoot = join(packageRoot, "..");

const candidateExecutablePaths = [
  // npm 正常安装时，平台子包与主包同级位于 node_modules/@agent-database-cli/*。
  join(installRoot, packageName, "bin", executableName),
  // 兼容极少数包管理器把 optionalDependencies 嵌套到主包 node_modules 的布局。
  join(packageRoot, "node_modules", packageName, "bin", executableName)
];

const repoFallback = join(currentDir, "..", "target", "release", executableName);
const devFallback = join(currentDir, "..", "target", "debug", executableName);
// 开发目录可能保留上次安装的平台子包，不能让旧程序抢先于当前构建运行。
const require = createRequire(import.meta.url);
const version = require("../package.json").version;
const packagedExecutablePath = candidateExecutablePaths.find(candidate => {
  const manifest = join(dirname(candidate), "..", "package.json");
  return existsSync(candidate) && existsSync(manifest) && require(manifest).version === version;
});
const finalExecutablePath = packagedExecutablePath
  ?? (existsSync(repoFallback)
    ? repoFallback
    : existsSync(devFallback)
      ? devFallback
      : undefined);

if (!finalExecutablePath) {
  console.error(`未找到平台二进制: ${packageName}`);
  console.error("请重新安装 agent-database-cli，确保 optionalDependencies 没有被禁用。");
  process.exit(1);
}

const env = { ...process.env, AGENT_DATABASE_CLI_PACKAGE_DIR: packageRoot };
const result = spawnSync(finalExecutablePath, process.argv.slice(2), { stdio: "inherit", env });
if (result.error) {
  console.error(result.error.message);
  process.exit(1);
}
// 子进程被信号杀死时 status 是 null，不能当成成功退出（否则 CI 和调用方都不知道失败）。
if (result.status === null) {
  const signalNumber = result.signal ? signals[result.signal] : undefined;
  process.exit(typeof signalNumber === "number" ? 128 + signalNumber : 1);
}
process.exit(result.status);
