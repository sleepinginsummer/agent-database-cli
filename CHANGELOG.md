# Changelog

## 0.8.1

- 更新数据库 Skill，已指定连接和只读查询时直接执行，遇到命令找不到时再排查环境。补充 MySQL 同名列、零行结果与 JSON 数值类型的示例。

## 0.8.0

- 配置编辑器统一连接导航、JSON 预览与源码、撤销和保存反馈。首次读取配置成功前禁止编辑，读取失败后可重新载入。
- 修复删除最后一个连接后不能保存、错误 JSON 破坏表单、保存时覆盖后续输入以及成功后错误提示残留的问题。
- 优化本机命令启动和后台服务启动等待。新增隔离端到端测试，可用 `npm run test:e2e` 运行。

- MySQL 结果有同名列时，第一列保留原名，后续列依次追加 `_2`、`_3` 等后缀，跳过所有原始列名。原先同名值会相互覆盖。比如 `SELECT 1 AS item, 2 AS item, 3 AS item_2` 现在依次返回 `item`、`item_3`、`item_2`。依赖旧覆盖行为的调用方请指定唯一别名。零行结果也保留 `fields`。
- MySQL 的 JSON 查询按 256 行或约 256 KiB 分批传输，成功后才输出。格式化结果超过 1 MiB 时使用临时文件，需有足够的临时目录空间。表格仍在内存中整理列宽。
- 只读模式拒绝多条 SQL，仅允许一个末尾分号。按方言识别行注释、引文和 PostgreSQL 嵌套块注释。启用只读或有效黑名单时，拒绝 MySQL、MariaDB 可执行注释和引号边界不明确的输入。请优先使用只读数据库账号。
- 新旧 daemon 使用独立的通信地址。升级前可用旧版 `daemon stop` 停止旧进程，或等它空闲退出。新版的状态和停止命令只操作新版进程。
- 修复跨网络分片时多字节字符受损，以及 Redis 集群按节点 ID 误读主节点地址的问题。

## 0.7.0

解除 CLI 具名参数的顺序限制，让 AI 和人工都能用更自然的顺序调用：

- `--format` 等全局参数和 `--db`、`--type`、`--table`、`--pattern`、`--limit`、`--command` 等子命令具名参数，可以放在子命令之前或之后，也可以与位置参数混排。
- 参数与值的配对关系保持不变，位置参数相对顺序不变，SQL 原文按原样传给驱动。
- 继续拒绝未知选项、重复选项、冲突选项和缺少值的选项；支持 `--参数=值` 写法，单独的 `--` 结束选项解析。
- 更新中英文 README、仓库内 Skill 与 `skills/agent-database-cli/SKILL.md` 的参数位置说明和组合示例。
- 不改变数据库驱动能力、只读模式与黑名单、凭据存储、daemon 或 MCP 接口行为。
- 验证：`cargo test --offline --locked` 72 项通过，5 项需要隔离 MySQL 环境的测试按配置忽略；Debug/Release 构建成功，`cargo fmt --check` 通过；使用空配置文件验证参数混排、重复及非法参数拒绝。未连接真实业务数据库。

## 0.6.1

- `secret.key` / `secrets.json` 写入改用带进程号与 UUID 的唯一临时名，写入或替换失败时清理临时文件，避免并发保存时争用同一个 `*.tmp`。
- 验证：`cargo test` 69 项通过、5 项实库测试忽略；`cargo check`、`cargo fmt --check` 通过。

## 0.6.0

凭据与安全：
- 修复 Oracle 凭据解码：`form_urlencoded::parse` 会把密码里的 `+` 解成空格、`&`/`=` 当分隔符截断，改用 `percent_encoding::percent_decode_str`（原生驱动与 SQLcl 两处）。
- 修复配置迁移把百分号编码过的密码再编码一次（存密文前先解码）。
- URL 脱敏改为按结构解析：`redis://:pw@host` 这类空用户名、含空格的密码不再漏判；正则改为编译一次复用。
- SQLcl 临时脚本目录 700、脚本 600，daemon 启动时清理超过一天的历史目录；`daemon stop` 改为优雅停止（等在途请求收尾 → 关闭连接 → 删 socket/pid），不再 `process::exit` 跳过清理。
- SSH 默认校验主机密钥（`accept-new`：首次记录指纹，之后不一致拒绝），新增 `sshTunnel.strictHostKeyChecking`；`sshTunnel.readyTimeout` 现在真正生效（之前硬编码 10 秒）。
- 编辑服务令牌改由环境变量传给子进程，不再出现在 `ps` 的命令行里。
- 只读模式补充拦截 SELECT 里的副作用函数（`pg_terminate_backend`、`setval`、`lo_export` 等）；`$$` / `$tag$` dollar-quoting 不再误判。
- 新建配置文件、`known_hosts.json` 直接按 600 落盘。

可靠性：
- Postgres / Redis 连接断开后自动重连并重试一次，不再一直失败到空闲回收。
- 新增查询行数上限 `maxRows`（默认 10000，`0` 表示不限）：MySQL/Postgres/Oracle/Mongo/Redis keys 都在达到上限时停止，输出带 `truncated: true`；`meta` 命令新增 `--limit`。
- daemon：pid 文件加排他锁防并发启动竞态；客户端请求加 90 秒兜底超时；单行请求限制 1MB、读超时 30 秒；配置管理器按配置路径分别缓存，多个 `AGENT_DATABASE_CLI_CONFIG` 不再互相踢连接；启动时清理旧版 `agent-database-cli-rs.*` 残留文件。
- `list` 不再吞掉配置解析错误：文件不存在才返回空列表，配置坏了直接报错。
- 配置迁移临时文件改为唯一名（含 pid + UUID），与编辑器保存不再撞同一个 `*.tmp`。
- 配置 URL 在加载时校验 scheme 与类型匹配，非法 URL 不再跑到驱动里 `expect` panic。
- Postgres 补齐 NUMERIC（按字符串保精度）、DATE/TIMESTAMP/TIMESTAMPTZ、UUID、JSONB、BYTEA；MongoDB 无法序列化的 BSON 类型不再静默变 `null`。
- Redis 集群：keys 元信息按 `CLUSTER NODES` 发现全部主节点后逐节点扫描；MOVED/ASK 最多跟随 3 跳。
- 包装层在子进程被信号杀死时返回非零退出码；`sync-version.mjs` 改用 `fileURLToPath`。
- `install-skill` 先复制到临时目录再原子替换，复制失败不会删掉旧 skill。
- 编辑页面按完整连接名匹配问题，名称互为子串时不再错误归属；编辑器连接测试超时放宽到 20 秒（覆盖 SSH 建隧道）。
- 表格输出按显示宽度对齐（CJK 不再错位），列查找改 HashSet。
- `docker-compose.yml` 端口只绑 `127.0.0.1`，并移除指向不存在文件的初始化挂载。
- 行为变更：配置里出现未知字段会直接报错（避免拼写错误被静默丢弃）；`readyTimeout` 缺省 10000ms。

## 0.5.0

- 新增 Redis TLS 支持：URL 使用 `rediss://` 时以加密连接访问，证书按内置根证书校验；集群模式下 `redisCluster.nodes` 同样支持 `rediss://`。
- 启动时把 rustls 的 ring 安装为进程级默认 CryptoProvider，修复 ring 与 aws-lc-rs 同时启用时首个 TLS 建连 panic 的问题。
- 限制：不支持跳过证书校验，自签证书与私有 CA 签发的证书无法通过校验；SSH 隧道会把 host 改写为 `127.0.0.1`，`sshTunnel` 不能与 `rediss://` 组合使用，除非证书本身覆盖该地址。
- 验证：58 项测试通过，5 项实库测试忽略；对本地 TLS Redis（自签证书）确认 TLS 握手与证书校验路径生效，`redis://` 明文连接与集群解析回归通过。公信证书的 `rediss://` 实库端到端尚未验证。

## 0.4.4

- 编辑页面的连接成功提示移至测试连接按钮左侧；重新测试或修改输入后清除旧提示。
- 分组与标签候选列表使用与页面一致的深色样式，支持筛选、方向键选择、回车确认与 Esc 收起。
- 补充浏览器回归验证：成功提示位置、分组候选键盘选择及关闭行为。

## 0.4.3

- 修复 GitHub Actions 的 macOS 14 runner 退役导致发布失败，Intel/ARM 构建分别使用 macos-15-intel 和 macos-15。
- 包含 0.4.2 的页面连接测试功能；0.4.2 仅部分平台包发布成功。

## 0.4.2

- 编辑页面新增「测试连接」，使用当前草稿验证连接，支持未保存修改和 SSH 隧道，不写配置文件。
- 测试中禁用重复点击，返回成功、失败或超时提示；校验令牌、配置与密钥引用。Oracle SQLcl 仍使用 CLI 测试。
- 验证：56 项测试通过，5 项实库测试忽略；覆盖连接成功/失败、鉴权、非法配置和浏览器按钮交互。

## 0.4.1

- 修复同一 MySQL 连接配置下慢查询阻塞后续请求：使用连接池并释放查询期间的管理器锁，缺省池上限为 4；显式 `pool_min` 较大时相应提高缺省上限，保留 URL 池参数。
- 新增 `AGENT_DB_QUERY_TIMEOUT_SECS`，默认响应期限 60 秒，覆盖连接初始化、排队和查询读取；MySQL 超时或任务取消仅清理当前连接，避免连接池槽位被慢查询占满。
- 修复空闲回收与新请求之间的竞态，使用请求使用权跟踪执行和排队状态；`daemon status` 新增 `inFlight` 并准确显示 `busy`。
- 新增 `AGENT_DB_DAEMON_IDLE_SECS`，daemon 默认空闲退出时间调整为 1800 秒；活跃请求覆盖接收到响应写完，避免长请求或响应写入期间误退出。单库 `keepAliveSeconds` 默认仍为 180 秒。
- Oracle SQLcl 改为异步子进程，超时或取消时终止进程并清理临时脚本；原生驱动接入 OCI 取消，仅 Client ≥ 18.1 启用往返超时，保留 Client 11.2/12.1/12.2 的查询兼容性。
- 同步中英文 README 和两份内置 Agent SKILL，说明超时语义、连接池会话差异和环境变量重启要求。
- 验证：59 项测试全部通过，包含 5 项 MySQL 8.4 实库集成测试与旧 Oracle Client 版本分支回归；release 构建、版本一致性、格式及 npm 打包预览检查通过。Oracle 原生取消路径尚未使用实库验证。

## 0.4.0

- 连接配置新增可选单层 `group` 和多个 `tags`，兼容旧配置，标签去除首尾空白、空项与重复值。
- `list` 新增 `--group`、`--tag` 精确筛选，同时传入时取交集；保留 `configured` 名称数组，新增 `connections` 展示元数据，不输出 URL 或凭据。
- 编辑页面支持「全部 / 按分组 / 按标签」展示、分类折叠、搜索和分组/标签编辑，多标签入口编辑同一连接。
- 每轮列表渲染按连接复用脏状态和错误状态，减少多标签展示的重复计算。
- 标签删除改用归一化数组索引，修复含 CR/CRLF 的标签经 HTML 属性转换后无法删除的问题。
- 同步中英文 README、示例配置及两份内置 Agent SKILL；清理 npm lockfile 中仍指向旧版本平台产物的记录。
- 验证：43 项测试通过，包含真实 Chrome 分类展示、标签增删、CRLF/LF 标签分别删除、保存重读与清空标签；release 构建、版本一致性、CLI 筛选冒烟和格式检查通过。

## 0.3.0

- 新增 `editor` 命令：`editor start` 启动本地编辑服务并打开页面，`editor stop` 关闭，`editor status` 查看状态；服务只监听 `127.0.0.1`，`/api/*` 需要一次性访问令牌。
- 页面支持按数据库类型可视化编辑连接配置、实时预览将要写入的 JSON、就地编辑 JSON 文本，并展示本机到数据库的访问路径（含 SSH 跳板）。
- 保存走完整校验：JSON 结构、配置规则通过后先备份 `config.json.bak`，再以临时文件加 rename 原子替换，并保留原文件权限。
- 页面只读写配置文件原文，不触发明文密码迁移；`passwordRef` / `passphraseRef` 默认显示为已加密，点眼睛才按需解密，解密结果只用于显示、不写回配置文件。
- 右侧 JSON 面板可与磁盘内容做行级 diff，只在边栏标出新增行和修改行，保存后标记清空。
- 页面源码按 `core / api / render / actions / boot` 拆到 `rust/assets/editor/`，由 `build.rs` 拼成单文件 HTML 后内嵌，对外交付仍是纯 HTML，构建期不引入 JS 工具链。
- 新增两层页面回归防线：页面脚本静态自检（抓到过一次真实的「调用已删除函数」），以及基于 headless Chrome 的页面 smoke（密文显隐、URL 输入实时同步、JSON 面板范围）。
- 编辑服务新增空闲自动退出：超过 `10` 分钟没有操作会自己退出并清理状态文件；页面在有操作时按分钟打点保活，临近超时会提示。
- 页面在服务已退出时给出可照做的报错（提示重新执行 `editor start`），不再只抛 `Failed to fetch`；心跳失败也会提醒一次，避免继续编辑却保存不进去。
- 修复「已加密」状态胶囊里图标与文字没有垂直居中（胶囊高度由行盒改为固定高度 + 弹性居中），并加了对应的布局回归断言。
- 编辑服务状态文件支持 `AGENT_DATABASE_CLI_EDITOR_STATE_DIR` 覆盖目录，仅用于测试隔离。

## 0.2.19
- 安全优化：数据库 URL 明文密码、SSH 隧道密码和私钥口令在首次使用连接时自动迁移到本地加密存储，配置文件仅保留 `passwordRef` / `passphraseRef`。
- 兼容性优化：保留明文字段改密入口，重新填写明文密码后下次使用会覆盖旧密文。

## 0.2.18

- Bugfix: `daemon status` 在 daemon 未运行或 Unix socket 残留时返回明确的未运行状态，避免直接暴露 `Connection refused`。

## 0.2.17

- 性能优化：daemon 数据库请求不再持有全局配置锁，改为按数据库连接粒度串行执行；不同数据库的慢查询不会互相阻塞。
- 稳定性优化：daemon 首次初始化同一数据库连接时增加初始化占位，避免并发冷启动重复创建 SSH 隧道和数据库连接。
- 安全优化：Redis keys 元信息查询改用 `SCAN` 分批读取，避免使用阻塞式 `KEYS`；只读模式下 Redis `KEYS` 命令会被拒绝。
- 安全优化：只读模式额外拒绝 PostgreSQL `SELECT INTO`、CTE 后接写操作，以及 MongoDB aggregate `$out` / `$merge` 等具备写入语义的查询。
- 易用性优化：daemon 空响应时返回明确错误信息，避免暴露底层 `EOF while parsing a value`。
- 质量优化：清理 clippy 报出的冗余代码写法，保持 `cargo fmt`、`cargo test`、`cargo clippy --all-targets -- -D warnings` 通过。

## 0.2.16

- Bugfix: 修复 Windows 下 daemon named pipe 客户端和服务端未实现，导致 `test`、`exec`、`meta`、`reset`、`daemon status` 等命令无法正常通过本地 daemon 工作的问题。
