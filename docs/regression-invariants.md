# 数据库 CLI 历史修复与回归约束

## 核对范围与结论

本地非浅克隆。`git log --all --date-order --oneline` 共 97 个提交，`git rev-list --count HEAD` 为 73，`git log --all --not HEAD --oneline` 另有 24 个。主线从 `a6f61f4`、`d65404a` 到 `f7a54df`。按提交及路径查阅，结合 `git show <提交> -- <路径>`、`CHANGELOG.md` 和当前测试核对。`f2ebbb2` 引入 Rust，`b3d63a5` 移除原 TS 实现和测试，旧测试不计为现有覆盖。合并、纯版本同步、说明、翻译、许可证和格式调整无独立修复时合并记录。未取回的远端历史不在范围内。

“已有”列出可搜索的测试名或前缀，“新增”位于三个文件末尾的 `regression_invariants`。建议验证和历史发布记录均不算本次执行。当前工作树另有启动入口、分批输出和 daemon 相关并行修改，本次只验证下述范围，不将未提交功能归于旧提交。

### 两个已复现并修复的缺口

- **SQL 行注释边界**。在回退点上，LF、CRLF 与默认只读、仅黑名单四种组合都曾漏判。现在先按方言解析引文、注释，再折叠空白。只读只允许单条查询。回归测试 `sql_line_comment_ends_before_next_statement`、`sql_boundaries_respect_dialect_and_keep_data_inert`、`blacklist_only_uses_the_original_boundaries_and_allows_unrelated_statements` 均通过。只调用本地策略函数，不向真实数据库发送写语句。
- **Redis 主节点地址**。`parse_cluster_master_routes` 现在按节点 ID、地址、标志的次序解析。`cluster_nodes_keeps_healthy_masters_with_node_ids` 覆盖重复行、健康和异常节点、总线端口与主机名后缀。未做真实集群验证。

方言依据见 [MySQL 注释](https://dev.mysql.com/doc/refman/8.4/en/comments.html)、[MariaDB 可执行注释](https://mariadb.com/docs/server/reference/sql-statements/comment-syntax)、[PostgreSQL 词法](https://www.postgresql.org/docs/current/sql-syntax-lexical.html) 和 [Redis CLUSTER NODES](https://redis.io/docs/latest/commands/cluster-nodes/)。PostgreSQL 按默认标准字符串和显式 E 字符串处理。会话自定义语法、存储函数副作用及 SQLcl 客户端指令不在完整性保证范围内。

```sh
cargo test --locked --offline regression_invariants
```

## CLI、策略、配置与编辑器

| 修复或演进 | 必须保持 | 现有证据、补测和缺口 |
| --- | --- | --- |
| `8f1c718`、`e877c44` | 具名项跨层移动时值不能被识别成子命令；等号和分离写法等价。重复的全局项不得被后者覆盖，`--` 后不再找子命令。 | `main.rs` 已有 `exec_preserves_values_in_any_order`、`meta_and_nested_commands_accept_interleaved_options`、`rejects_invalid_arguments_and_respects_end_of_options`。新增 `meta_permutations_bind_values_and_reject_cross_level_duplicates` 穷举 5! 种顺序和 16 种写法，每组检查解析字段，再追加冲突格式并检查错误类型。未覆盖全部嵌套排列或非 UTF-8 参数。 |
| `6ea8819`、`708b9eb`、`10b2ce0`、`aa91a9e`、`9a7c977` | 默认只读与黑名单各自有效。字段名中的子串、引文、注释不误判；真实写入、写入 CTE、SELECT INTO 和已列副作用函数应拒绝。 | 已有 `postgres_select_into_is_not_read_only`、`cte_followed_by_insert_is_not_read_only`、`side_effect_functions_are_not_read_only`、`dollar_quoting_does_not_trip_read_only_check`。新增 `sql_blacklist_and_readonly_distinguish_data_from_statements` 检查 4 个词 × 2 种策略 × 4 种上下文及追加写关键字的反例。行注释见上方修复记录。不能据此保证完整 SQL 方言覆盖。 |
| `a903288`、`aa91a9e`、`9a7c977` | MongoDB 校验对象和 pipeline，聚合写阶段不可当只读；游标受限，BSON 转换失败不能静默成为 null。 | 已有 `mongo_aggregate_with_out_is_not_read_only`、`mongo_aggregate_with_merge_is_not_read_only`、`mongo_find_is_read_only`。仍需对非法结构、数值边界、特殊 BSON 和游标截断做驱动层验证。TS 时代具体 limit 缺省值不能直接套用。 |
| `451cdd5`、`9a7c977`、`f241b36` | 数据库及隧道口令迁移后只保留引用，百分号编码只解一次；配置与密钥库临时名各自唯一，失败收尾不覆盖其他写入。敏感输出遮盖空用户名及键值形式。 | 已有 `load_config_migrates_database_url_password`、`load_config_migrates_ssh_password_and_passphrase`、`masks_url_password_including_empty_username`、`masks_key_value_secrets`。SQLcl 新测不经过迁移。唯一临时名不证明并发更新无丢失，缺多进程写入、替换失败、权限和残留检查。 |
| `9a7c977` | 缺文件才允许空列表，坏配置、未知字段、连接类型与 scheme 不一致应报错。新文件收紧权限。 | 已有 `missing_config_is_none_but_broken_config_errors`、`rejects_unknown_config_fields_instead_of_dropping_them`、`rejects_url_scheme_mismatch`。权限继承和多次读取间配置改变仍需隔离文件系统验证。 |
| `a244379`、`eaa384d` | 本机编辑 API 要鉴权，查看仅限引用，原文读取不触发迁移；保存先校验、保留备份。标签按索引删除，换行差异不丢失，list 用交集且不暴露凭据。 | 已有 `api_requires_token`、`secret_payload_only_serves_referenced_refs`、`load_config_payload_keeps_raw_text_untouched`、`save_config_writes_file_and_keeps_backup`、`listing_filters_metadata_without_exposing_credentials`、`page_smoke_covers_url_secret_and_scope`。浏览器 smoke 覆盖布局及分类，未在本次启动。 |
| `194f661`、`87dcb33`、`9a7c977` | 草稿测试不写盘，非法引用拒绝；编辑后旧成功提示失效，按完整连接名定位。分类键盘选择可取消；令牌不进进程参数，超时需容纳隧道建立。 | 已有 `test_connection_checks_draft_without_saving`、`test_connection_rejects_invalid_drafts_and_unknown_secrets` 及 `editor/page_smoke.rs`。缺互为子串名称的并发响应、进程参数检查及慢隧道验证。 |

## daemon、连接和生命周期

| 提交 | 必须保持 | 现有证据、补测和缺口 |
| --- | --- | --- |
| `615a25d`、`3d546ee`、`7ad5cf8`、`3db1d09` | Windows 客户端和服务端共用命名管道地址，Unix 使用 socket；改名后配置根和运行时地址一致。请求按行传送。 | 查 `daemon/paths.rs`、`client.rs`、`server.rs` 的平台分支。TS 路径测试已移除。需 Windows 双进程覆盖冷启动、已有管道及断开。 |
| `aa91a9e`、`1240410`、`4375247` | 停止状态报告 `running=false`，运行中保留 connections。请求解析、业务错误和 panic 返回失败响应，空响应单独诊断。 | 已有 `status_data_keeps_connections_and_adds_running_flag`。新增 `daemon_wire_preserves_payloads_and_legacy_omissions` 检查六种动作、四种含控制字符等文本、metadata limit 缺省及边界、成功和错误字段、旧结果省略 truncated。只验证 serde 类型，不覆盖实际 panic 捕获、坏 JSON、残留 socket，亦无法区分所有连接失败原因。 |
| `eb99102`、`aa91a9e`、`2b04a57`、`9a7c977` | 取到连接管理器后释放全局锁，按配置路径分别缓存，热更新不误关其他配置；初始化失败或取消后允许重试。 | 已有 `cancelled_initialization_clears_slot_and_wakes_waiters`、`reset_waits_for_existing_lease_without_closing_replacement`。缺两个同名连接分属不同配置、交替请求同时重载的测试。 |
| `2b04a57` | 初始化、排队、执行共享截止时间。回收不能关闭在用连接，取消归还使用权；同库 MySQL 并发不串行，超时不清空共享池。显式池参数、TTL 和大 pool_min 保留。 | 已有 `pool_defaults_preserve_explicit_constraints_and_ttl`、`active_lease_survives_idle_cleanup_and_refreshes_activity_on_drop`、`timeout_releases_busy_state_and_cleans_only_old_adapter`、`queued_request_timeout_and_task_cancellation_balance_leases`。MySQL 驱动和管理器共 5 个隔离实库测试默认忽略，本次未跑。 |
| `2b04a57`、`9a7c977` | 活跃计数持续到写完响应，停止先拒新请求再等待收尾。启动持 pid 锁，限制行长 1 MiB、读取 30 秒及客户端等待；清理旧运行文件不能误伤活动实例。 | 已有 `response_write_keeps_request_active_and_shutdown_excludes_new_requests`、`aborted_and_failed_requests_release_activity`。缺并发进程抢锁、半包、UTF-8 跨读缓冲、超长行、停止宽限期和清理范围测试。JSON 往返不能证明分包正确。 |
| `eb99102`、`a7c170d`、`9a7c977` | SSH 隧道遵守 readyTimeout，首次记录后拒绝主机身份变化，集群重定向需使用相应节点映射。 | 查 `ssh_tunnel.rs` 和 `redis_driver.rs`。新增 URL 测试只验证地址改写，未触碰 known_hosts，未验证主机登记、隧道超时、端口释放或多节点连通性。 |

## SQLcl、Redis 和其他驱动

| 提交 | 必须保持 | 现有证据、补测和缺口 |
| --- | --- | --- |
| `06257cd`、`a903288`、`5a96a9a`、`aa91a9e`、`9a7c977` | SQLcl 按本次标记截取，首个 JSON 的 columns/items 映射为字段和行，不吞尾随提示；结果中的错误字样不能当故障，标记外和 stderr 的错误仍须识别。 | 已有 `parse_sqlcl_output_uses_markers_and_sqlcl_json_shape`、`parse_sqlcl_output_ignores_trailing_text_after_json`。新增 `marked_rows_and_errors_stay_separate_across_limits` 组合 LF/CRLF、三类错误字样、0–5 行、0–6 上限，核对行前缀、计数和是否超限。未走子进程置位、stderr、非零退出，缺标记和多结果集不保证可靠。TS 对 SQLcl 元命令的限制未见同等 Rust 测试。 |
| `5a96a9a` → `9a7c977` | Oracle URL 的 `+` 保持原意，编码的分隔符和 Unicode 仅解码一次，不能按表单切分。 | 已有 `build_connect_string_decodes_url_credentials`、`percent_decode_keeps_plus_like_the_real_password`。新增 `userinfo_decodes_once_without_form_splitting` 穷举 8×8 密码片段并核对完整连接串。未调用 SQLcl 或原生驱动，不能推断两者登录结果相同。 |
| `2b04a57`、`9a7c977` | 取消 SQLcl 必须终止子进程并清理脚本，目录和文件分别限制为 0700、0600；OCI 调用超时须兼容旧客户端。 | 已有 Unix 假进程 `sqlcl_timeout_and_cancellation_kill_process_and_remove_script`、`legacy_clients_skip_unsupported_call_timeout`、`supported_clients_set_remaining_timeout_and_propagate_errors`。仍需验证过期目录清理、权限、Windows 进程和真实 OCI 取消。 |
| `5a96a9a`、`aa91a9e`、`9a7c977` | Redis PING 可只读，KEYS 不直接放行。元信息用 SCAN，按主节点发现并去重，限制结果量。 | 已有 `redis_ping_is_read_only`、`redis_keys_is_not_read_only`。主节点解析见上方修复记录。游标跨批、重复键、未映射节点、上限处 truncated 尚未做集群验证。 |
| `a7c170d`、`7165bbe`、`9a7c977` | 识别服务端和驱动格式的 MOVED/ASK，目标来自节点清单或隧道映射。ASK 需要先 ASKING，重定向次数有限。 | 新增 `redirects_accept_server_and_driver_spelling_only_as_tokens` 穷举大小写、冒号、空白、三种目标和缺目标、伪前缀。`tunnel_rewrites_only_the_endpoint` 组合协议、用户信息、库路径、主机和端口。未验证槽号合法性、实际 ASKING 顺序、连续三跳边界和连接复用。 |
| `3d35a91`、`a0caeef`、`875fc23` | 普通和 TLS Redis 地址不混淆；启动时安装默认 provider，避免依赖同时启用多个实现时首次连接失败。 | 已有 `redis_url_is_parsed_as_plain_address`、`rediss_url_is_parsed_as_tls_address`。仅解析地址。未验证首次握手、证书信任及改写到回环地址后的名称匹配。 |
| `5560168`、`9a7c977` | Postgres 按 sslmode 选择连接策略，MySQL URL 归一化保留 TLS 参数。Postgres 数值须保精度，日期、UUID、JSONB 和二进制应正确输出。 | 已有 `default_prefers_tls_without_verification`、`disable_uses_plaintext`、`require_forces_tls_without_verification`、`verify_modes_enable_certificate_verification`、`tls_params_survive_url_normalization`。未验证服务端协商和各类型读回。 |
| `9a7c977` | Redis 和 Postgres 断连后清缓存并有限重试；各适配器尊重 maxRows，0 表示不限制，截断结果要标明。 | SQLcl 行限制与消息省略有新增测试。未验证驱动故障分类、写操作重试副作用、各游标内存峰值。SQLcl 是收集输出后截行，不能推断内存有硬上限。 |

## 安装与发布

| 提交 | 必须保持 | 证据与缺口 |
| --- | --- | --- |
| `aeb01c4`、`5b6bbf0`、`3d546ee`、`b3d63a5`、`695ffd0`、`1c69e54` | TS 时代 prepare 依赖已退出。Rust 入口须找到同级或嵌套平台包，兼容 Windows 后缀；构建依赖与目标平台相容。 | 对照 `bin/agent-database-cli.js` 和 Cargo 清单。新增 `release_entry_and_platform_versions_match_native` 检查 bin 文件存在、锁根、Cargo 和五平台引用版本。未模拟两种 node_modules 布局、无平台包、实际执行权限和打包清单。 |
| `aa2e6b7`、`fdcdb5e`、`ae6d42d`、`971bd21`、`eaa384d`、`87f7c79` | 旧平台版本不能污染锁文件，发布准备不依赖尚未可用的可选包；主包、Cargo 和 tag 必须一致。 | 新增清单测试只查根记录；查 `publish.yml` 版本门禁、`release.yml` 的安装参数和 `scripts/sync-version.mjs`。未模拟 tag 不匹配或旧平台解析记录残留。 |
| `629f4a0`、`c1aad01` | 更新 Release 保留已有说明，重复运行不叠加相同注释；两种 macOS 架构均有 runner。 | 对照两个 workflow。0.4.2 曾部分平台发布成功，需核对所有包后再判定发布成功；本地不能证明镜像可用或远端状态。 |
| `bab9563`、`9a7c977` | 启动器保留失败和信号退出语义，版本脚本处理文件 URL；Skill 复制失败不损坏原目录。表格按显示宽度对齐，本地容器只绑定回环。 | 查 `bin/agent-database-cli.js`、`main.rs` 安装路径、`output.rs`、`docker-compose.yml`。缺信号退出、含空格路径、复制失败和混合宽度快照。本次未安装、运行容器或访问用户目录。 |

## 仅在其他引用可达的 24 个提交

以下按 `git log --all --not HEAD` 分组。功能相似时分别指出主线证据，不能把旁支提交或其测试当成已合并。

| 旁支提交 | 历史约束与当前缺口 |
| --- | --- |
| `5777607`、`a770849`、`7417973`、`8e021ff` | 查询超时、Oracle 取消、空闲门禁、MySQL 池与最小连接数。主线独立核对 `2b04a57`；池参数取主线测试预期，不照搬旁支默认值。 |
| `d4f821d`、`60ab6a4`、`e4042a9`、`631f393` | 启动减少往返及重复编译正则。主线 `9a7c977` 有关键词缓存；上述策略测试不证明耗时收益，也未验证旁支 shim。 |
| `bff1205`、`906422b`、`35bab48`、`4e86df7`、`4fd4662` | REPL、MCP、别名及后续移除 daemon 的演进。`35bab48` 要求使用 daemon 实报地址，避免跨语言推导不一致。当前 CLI 没有该 MCP 入口，无可直接运行的对应测试。 |
| `0509518`、`d9d0360` | Postgres TLS 和错误链信息。主线以 `5560168` 及脱敏测试为准，未证明嵌套错误链完整保留。 |
| `de32635`、`1455a4c`、`52bb9e8`、`ef2ae55` | 旁支更换 npm 作用域、改 GitHub 下载、修复二进制自报版本落后。主线仍用五个平台包，版本一致性可对照新增测试，下载器无现行回归入口。 |
| `39d12c8`、`e29c8ba`、`d6e8dc9`、`45db14a`、`24d505c` | 说明、语言和帮助变更，未将旁支的英文文案当作主线错误契约。 |

## 其余主线提交索引

下列提交与上表、范围说明去重后覆盖本地全部 97 个提交，可与 `git log --all --format=%h` 对照。

- 版本准备、发布标记及平台说明有 `e1b8003`、`466b6cb`、`c13c1c1`、`2a4c369`、`9764080`、`60713cb`、`1bd3c92`。`3c4c312` 处理格式及参数类型，`1e425ae` 同步许可证和打包信息。
- Oracle 使用说明及示例有 `efb9011`、`0d58810`、`25fe010`。安装、Skill 与更新指引有 `8c0d9c6`、`9032d88`、`b133f95`、`aa6bec1`、`cf2e5cc`。`f555ada` 是读取配置前的沟通要求，不能当作程序内的访问控制。
- 文档、截图、徽章有 `2a5f643`、`5ef60ed`、`a37d669`、`aa1bcc2`、`622a303`、`a4767d8`、`501dd3b`、`bbc8c4d`。

## 本次本地验证

下列本地筛选共 33 项通过，包含本次历史核查新增的 10 项测试。完整测试 91 项通过，5 个需要隔离 MySQL 的测试保持跳过。真实 MySQL 仅用只读常量查询另行验证，见 [性能记录](cli-performance.md)。

```sh
cargo test --offline --locked -- regression_invariants cli_tests:: security::tests:: parse_sqlcl_output_ percent_decode_keeps build_connect_string_decodes redis_url_is_parsed rediss_url_is_parsed
```
