# 33 入口逐动作能力与证据审计

审计日期：2026-12-12。代码冻结点为 master
`ebfefcb8c379a3d966069ea6a608d2edd4bfa4b0`；本工作区合并点 `9d3c3d3`。
这是独立证据清单，不更新旧总报告，不宣称本轮重新运行全部集成测试。
后续修复应以其独立提交/验收记录为准，不能倒推冻结点已经支持。

## 口径

入口以 [compatibility_command](../src/cli.rs) 的 33 个匹配项为准，包括
`kafka-e2e-latency.sh`，不是只数 clap 的管理类子命令。
同一入口下的动作、输出模式和版本不能相互代替验收。

| 标记 | 含义 |
|---|---|
| V 已验证 | 已有真实运行/官方差分记录；仅限行内列出的场景、版本和构建。不是本轮新跑，也不是当前 master 全矩阵重跑 |
| V历史 | 旧报告记载通过且存在对应 live 断言；缺新版本逐动作归档或断言较弱，不能扩展为完整语义验收 |
| T 实现未验证 | 执行路径存在，但只有单元/codec/fixture 定义、空结果、dry-run 或失败边界；缺该正向场景的运行闭环 |
| G 可实现缺口 | 具体无效参数、行为差异或尚未实现；SDK 没有接口不是 Kafka/Rust 不可能实现 |
| S 服务端限制 | 已知版本/endpoint/授权或配置边界；API 被公布也不代表该请求一定能成功 |
| J JVM-only 差异 | 任意 Java 类加载及 Java 客户端/JVM 内部状态不能在现有原生进程中原样存在；原生等价功能仍可另行实现 |

“测试存在”“CI 已接入”“schema 可编码”均不能单独升级为 V。单次 exit 0
不能证明 mutation 生效；优先要求读回、实际数据、成员变化、物理文件或拒绝前后状态。
仅有 empty list 的测试，不证明存在活跃 group 时的 describe/reset/delete。
V历史是弱证据披露，不作为发布验收通过票。

## 优先处理的确定残差

以下为冻结点源码证据，**尚未以新故障集成实测**；不是本轮已修复的功能。

| ID / 优先级 | 具体问题与源码定位 | 可复核反例 / 应补的验收 |
|---|---|---|
| G1 / P1 | [read_delete_records](../src/commands.rs#L14142) 将任何负 offset 判非法，拒绝官方 `-1` high-watermark sentinel | JSON 中一个合法 topic/partition 的 `offset:-1` 在请求前失败。官方 `RecordsToDelete.beforeOffset` 明确支持 -1；应实际生产后截到 HW，并读回 earliest/低水位。小于 -1 仍须拒绝 |
| G2 / P1 | [build_replica_verification_plan](../src/commands.rs#L2412) 使用 `Regex::is_match` 子串匹配，而原版 `TopicFilter.IncludeList` 用 `topic.matches(regex)` 全串匹配；未做原版逗号、空格和首尾引号规范化 | `events` 会误选 `archived-events`；`events,orders` 不按原版并集处理。应通过真实双 broker topic 选择和官方工具差分验证。Rust/Java 正则方言全量兼容是另一个边界 |
| G3 / P1 | [log_dirs](../src/commands.rs#L16431) 仅按 `directory.topics -> topic.partitions` 展平输出；目录没有 topic/partition 时整条目录（包括 error/capacity）被丢弃 | 健康空目录不可见；失败目录若 topics 为空会消失并可能得到空成功。应保留目录层信息和实际错误，并用真实空目录/失败目录或真实响应代理验证。不要凭此直接改变官方允许的 exit 0 |
| G4 / P2 | [Share perf](../src/commands.rs#L4121) 的 `--fetch-size` / `--socket-buffer-size` 只有正数校验；[builder](../src/commands.rs#L4291) 没收到这两个值 | CLI 接受不同正数但网络配置不变。vendor 中存在内部 `fetch_max_bytes`，是否需要新增原生 setter/网络 socket 路径须继续核对；不能把 SDK 暂无公开 setter 当永久限制 |
| G5 / P2 | [DescribeTopicArgs](../src/cli.rs#L746) 声明 `--partition-size-limit-per-response`，全 src 无读取此字段的执行引用 | 当前不是 DescribeTopicPartitions 分页上限。应原生分页实现，或明确拒绝该能力，不能静默忽略；librdkafka Metadata 的分片/缓存不等于此参数 |
| G6 / P2 | [JKS audit](JKS_AUTH_AUDIT.md) 明确仍未交付 JKS loader；config 当前只是将 Java store location 名称映射到 PEM 路径 | PEM/mTLS 成功不能升级为真正 JKS 支持。原生解析、UTF-16 密码、modified UTF-8、完整性和损坏长度校验均可实现；不是 JVM-only 不可能项 |
| G7 / P2 | 参数/帮助残差：[DumpLogArgs](../src/cli.rs#L1044) 五类 decoder 帮助仍写 `not implemented natively` | 与已合入 dedicated decoder/官方 corpus 不符，是帮助文案过期，不是五类功能仍缺失 |

G1 的官方依据为固定 Kafka 源码 `89ccd6a1260130e1a5ea83a0aa98a7d397482ace`
中 `clients/.../admin/RecordsToDelete.java` 的 -1 文档，以及
`tools/.../DeleteRecordsCommand.java` 将 JSON offset 原样传入 beforeOffset 的代码。
G2 的依据为同提交 `tools/.../filter/TopicFilter.java`。本审计读取了本地固定源码，
不是将 trunk 文档或 protocol schema 当作 broker 运行结果。

### 错误输出与 exit 0：必须分别处理

| 路径 | 冻结点行为 | 审计判定 |
|---|---|---|
| groups reset-offsets | active group 放入 group_errors；`write_reset_rows` 在表格/JSON/CSV 输出错误后仍可能 Ok | 原版 ConsumerGroupCommand 对 active group 也是 printError 后返回空计划。记录自动化风险，不能未经 oracle 判定就改成不兼容的非零 |
| groups validate-regex | invalid regex 输出 valid=false，但函数返回输出成功 | 原版 validateRegex 捕获 PatternSyntaxException 后打印而不 exit；不是“伪实现”。剩余是 Rust regex 与 Java Pattern 方言差异 |
| delete-records | per-partition errors 保存在 MutationRow，`write_mutation_rows` 本身不转 Partial | 原版逐 partition catch 后打印错误，也可正常退出。须让错误可见，不能因 exit 0 断言每个分区删除成功；与 G1 无关 |
| Streams reset / topology | `write_streams_reset_rows`、`write_streams_topologies` 可以打印 errors 后 Ok | 自动化调用须检查 errors。尚缺真实 Streams topology/失败操作和官方退出语义差分，暂不称已确认兼容或已确认 bug |
| offsets / log-dirs | 查询行内错误不自动转进程失败；log-dirs 还存在 G3 的错误目录丢失 | “错误可作为查询数据返回”与“错误被丢弃”必须分开；G3 是信息丢失，优先修复 |
| api-versions --broker 不存在 | 仅过滤 endpoint，可能返回空成功 | 原生扩展参数的空选择策略尚缺约定/负向测试；不是已证明的官方不兼容项 |

`output::write_value_with_errors` 是输出函数，返回 Ok 只代表写出成功，不负责
业务错误分类。不能将项目内所有此类调用机械替换为 Err。
ACL empty authorization 假成功已有协议校验修复，不在未修复清单里。

## 证据索引

| 编号 | 可复现资产与证据范围 |
|---|---|
| E1 | [旧总报告](KAFKA_COMPATIBILITY_REPORT.zh-CN.md) 的 Kafka 3.6.2/4.3.1 历史验收；[3.x](../tests/kafka_3_integration.rs)、[4.x](../tests/kafka_4_integration.rs)、[depth](../tests/kafka_4_depth_integration.rs)、[full](../tests/kafka_full_integration.rs)。历史统计/“已支持”不是当前逐动作全绿；其中部分断言只查 success/header |
| E2 | [多 broker 脚本](../scripts/test-multi-broker.sh) 与 [开发计划既有运行记录](DEVELOPMENT_PLAN.zh-CN.md)：三节点 RF3/ISR 丢失恢复、实际迁移、preserve/清理 throttle、preferred election；不是空迁移/同副本 no-op |
| E3 | [Controller 验收](../tests/fixtures/kafka-controller/VALIDATION.zh-CN.md)、[broker input/部分目录结果](../tests/fixtures/CONTROLLER_BROKER_INPUT.md)：独立 controller、安全/故障切换、成员实际改变、双 cluster 身份检查、真实 broker/logdir 迁移与重启 |
| E4 | [ACL native](../tests/fixtures/ACL_NATIVE_AUDIT.md)、[legacy](../tests/fixtures/ACL_LEGACY_AUDIT.md)：4.3.1 broker/controller、USER/token/新操作、真实授权/host/prefix/deny；3.6.2 实际 v1/v2 请求、授权拒绝及旧 controller 能力拒绝；mixed decode 仍区分单元和真实服务器 |
| E5 | [鉴权矩阵](../tests/fixtures/kafka-auth/README.md)、[mTLS](../tests/fixtures/kafka-mtls/README.md)、[token](../tests/fixtures/kafka-token/README.md)、[token+mTLS](../tests/fixtures/kafka-token/TOKEN_MTLS.md)、[controller token](../tests/fixtures/kafka-token/CONTROLLER_TOKEN.md)。仅表内 transport/机制/API，不是所有动作鉴权笛卡尔积 |
| E6 | [Share completion](../tests/fixtures/SHARE_COMPLETION_ACL.md)、[fixture](../scripts/test-share-completion.py)、[多 broker partial](../scripts/test-share-partial.py)：真实 broker/frame proxy 下 sync/async/auto、延迟/丢包/ACL、退出 drain、逐 partition 两成功一失败；不能推广成全部 Share 版本兼容 |
| E7 | [Replica faults](../tests/fixtures/REPLICA_FAULTS.md)、[真实 proxy fixture](../tests/fixtures/verify_replica_faults.py)：实际 RF2/ISR2 磁盘数据，offset/有效 CRC 差异、畸形 magic/length/overflow、错误退出和清理；原版 offset JVM 关闭挂起的强制清理单独披露 |
| E8 | [Offline README](../tests/fixtures/README.offline.md)、[官方验证](../tests/fixtures/verify_offline.py)：二进制 checkpoint 官方 reader、三种 format 真启动、SCRAM；不是仅检查文件存在 |
| E9 | [storage quorum](../tests/fixtures/verify_storage_quorum.py)：三 controller 同 voter bootstrap、独立 broker、observer/voter 加入和重启、依赖新 voter 的多数派实际写入；对应 9febc43 |
| E10 | [storage mapping oracle](../tests/fixtures/verify_storage_mapping.py)、[空 PATH corpus 测试](../tests/storage_mapping.rs)：Kafka 4.3.1 映射/依赖/streams.version 默认值；对应 0f9c5a4。不能用它验证另一个 `features_local` 实现的全部未来版本 |
| E11 | [legacy oracle](../tests/fixtures/verify_legacy.py)、[版本 oracle](../tests/fixtures/verify_decoder_matrix.py)、[decoder corpus](../tests/decoder_versions.rs)：magic0/1 压缩/损坏、78 官方 record/version cases 加一个 schema-only，238 正常/截断/未知/legacy checks；不能把 schema-only 当官方类差分 |
| E12 | [Perf audit](../tests/fixtures/PERF_NATIVE_AUDIT.md)、[date oracle](../tests/perf_date_java_integration.rs)、[real perf](../tests/fixtures/verify_perf_native.py)：七时区 1456 date 差分，真实 native/Java 各 producer/consumer，200 条/6400 payload bytes；不包含 locale/week 全历法，也不证明 Share fetch/socket 参数有效 |

本轮只读复核还找到既有运行日志。以下为日志文件名和 SHA256，不提交日志/机器路径，
不声称它们由冻结点 master 新构建生成：

| 日志 | SHA256 | 实际终态 |
|---|---|---|
| kafka-share-final.log | f9571bd8a4f491b2626f648021375a962d77579a47481d7e2aa359bfb2f134b0 | completion/ACL integration 1 passed |
| kafka-share-partial-final.log | e0a00ef290edfdf8b73b62f3b28aa08bba552e75de6ab24a5f8ee726ac4d288f | sync/async/auto 各两确认一拒绝，1 passed |
| kafka-mtls-native.log | 82a75e9859428c8e590b3018cd3c987e7dc2d1d6dd2dae0dce08cb58f7429ea1 | 4 positive / 32 refusals |
| kafka-token-mtls-native.log | bf231a79e52d07c407a5ce0031efdde6dea40dc4cad3731f837025ff3abc47a2 | 2 positive / 40 negative |

更早 `kafka-share-final-both.log` 有 partial Auto 失败；之后上述 partial-final 明确通过。
保留这个时间顺序，不能将较早失败包装成全绿，也不能忽略后续修正后的通过。
当前 master 的全量重新验收仍须父工作区执行/整合。

## 33 入口逐动作矩阵

下面 CLI 名称均对应 `kafka-<原版名称>.sh`；console 原版名在入口列单独标出。
每行 V 都受证据索引和行内限制约束；混合标记表示已验证部分与残差同时存在。

### Topic、数据与性能：入口 1–11

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 1 topics | list | V历史 | E1；常用 name/internal 过滤，不是全 Java regex |
| 1 topics | describe | V / G | E1/E2 的实际副本/ISR 与掉队过滤；分页参数 G5 未生效 |
| 1 topics | create | V | E1/E3/E5/E7 实际建 topic 后读写；手工 assignment/RF2 有实际数据 |
| 1 topics | alter | V历史 | E1 分区增长/assignment；不等于所有并发/权限失败组合 |
| 1 topics | delete | V历史 | E1 真实删除路径；大量 topic 的混合错误非全矩阵 |
| 2 produce（console-producer） | 内置行输入、sync/async、key/header/null、配置 | V历史 / J | E1/E5 的真实数据/拒绝；任意 Java line-reader 类加载不支持，明确 Unsupported |
| 3 producer-perf-test | random/file/monotonic payload、key 分布、限速/warmup | V历史 / G | E1；Java Scanner/regex 的完整边界未穷尽，未读取 payload_monotonic 字段本身不等于无效：clap 互斥约束选择剩余 payload 分支 |
| 3 producer-perf-test | transactional producer | V历史 / T | E1 有事务 producer smoke；不证明事务异常恢复或跨 broker fencing |
| 3 producer-perf-test | metrics/summary | V / J | E12；真实应用计数与 native-librdkafka 快照；不是 Java sensors 全集 |
| 4 e2e-latency | 同步生产消费、自动建 topic、key/header 校验 | V历史 | E1 live data/perf 场景；旧版本/故障/权限组合非全量 |
| 5 verifiable-producer | JSON delivery/结束事件、limit、key/time/value | V历史 | E1 live verifiable 场景；Java异常 FQCN/完整事件逐字不保证 |
| 6 verifiable-consumer | classic、assignment/records/commit、close | V历史 | E1；close-timeout 有执行循环，不是仅解析 |
| 6 verifiable-consumer | KIP-848/static membership/assignor | V历史 / T / J | E1 代表性路径；全部 rebalance 故障矩阵未验收；仅内置 Java assignor 名称映射，不加载任意类 |
| 7 consume（console-consumer） | topic/group/partition/offset、内置 formatter | V | E1/E5/E7/E12 实际消费与 TLS/SASL/ACL 拒绝；Java formatter/deserializer 插件为 J |
| 8 consumer-perf-test | topic/include、timeout/周期/summary | V | E1/E12 真消费计数和日期差分；rebalance 时间为 native assignment 观测，不宣称 Java callback 精度 |
| 8 consumer-perf-test | fetch/socket 参数、metrics/date | V / G / J | classic fetch/socket 确实写 native config；E12 核心 dates/native metrics 通过；完整日期/regex 和 Java sensors 有边界 |
| 9 share-consume（console-share-consumer） | accept/release/reject、formatter、timeout | V历史 / V / S / J | E1 的消费与 E6/E5 授权拒绝；需要服务端 Share 能力；任意 Java 插件不支持 |
| 10 share-consumer-perf-test | 多 consumer、周期/逐 consumer/summary、date | V历史 / V | E1 的 live Share；date 与 E12 同一 formatter，不能称本轮重新运行全部 Share perf |
| 10 share-consumer-perf-test | fetch/socket 参数、metrics | G / V历史 / J | G4 参数无效；现有 krafka connection metrics 是 native，非 Java/librdkafka sensor |
| 11 verifiable-share-consumer | Sync | V | E6；真实 commit、部分成功与失败单独事件 |
| 11 verifiable-share-consumer | Async / Auto | V | E6；有界队列、真实回调、超时/ACL/drain、两 broker 部分成功；已不再是 commit_sync 伪异步 |
| 11 verifiable-share-consumer | renew/ack pattern、reset/verbose | V历史 / T | E1/E6 部分路径；每种 pattern 与服务端 Share 版本的全组合未证明 |

### 离线与副本：入口 12–14

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 12 replica-verification | 正常 RF2 / lag / 掉队恢复 | V | E2/E7 实际数据；不是单元构造 batches |
| 12 replica-verification | offset/CRC mismatch、畸形帧/退出 | V | E7；offset Rust exit1；CRC 报警继续；原版 JVM oracle 强制清理有单独标记 |
| 12 replica-verification | topics-include | G | G2 选择语义差异；E7 使用锚定正则，未覆盖此反例 |
| 13 dump-log | magic2 `.log`、压缩、CRC、截断/未知 | V | E8/E11；gzip/Snappy/LZ4/Zstd 代表性 fixture，不是所有 Kafka 未来 batch version |
| 13 dump-log | magic0/1 原始/压缩日志 | V | E11 官方旧格式 corpus 正常/损坏；不要求 JVM 运行时 |
| 13 dump-log | offsets / transaction / cluster / remote / share decoder | V / T | E8 五类官方代表 fixture；E11 扩展 record/version 矩阵不包括 Share 全族；未来/未覆盖类型版本仍须显式失败 |
| 13 dump-log | index/timeindex/txnindex、producer snapshot、KRaft snapshot/control | V / T | E8/E11 指定版本/corpus；未知 snapshot/record 版本拒绝；不能称所有版本已验证 |
| 13 dump-log | 自定义 key/value decoder 类 | J / G | 原生只支持内置 StringDecoder；可另写原生 decoder，不会加载任意 Java 类；帮助过期见 G7 |
| 14 storage | random-uuid | V | E8/普通 binary tests；合法 Kafka UUID，不证明 format |
| 14 storage | info | V | E8 format 后读回、未格式化/不一致路径；problem 返回 Err，不是仅打印成功 |
| 14 storage | format static/standalone/initial + feature/SCRAM | V | E8 官方 reader 和三种真启动，双机制登录，负输入/写失败保护；默认 release 保守且明确，不冒称与最新版默认相同 |
| 14 storage | format 多 controller / no-initial 加入既有 quorum | V | E9 observer→voter、重启、实际多数派 metadata 写入 |
| 14 storage | version-mapping | V | E10 Kafka4.3.1 oracle 的支持 release/alias；不是转介文本，不依赖运行时 Java/Python |
| 14 storage | feature-dependencies | V | E10 已知 feature levels、非法值非零；experimental/future format 限制是当前实现范围，不是 Kafka 原生不可能 |

### Group 与 Streams：入口 15–19

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 15 groups（consumer-groups） | list | V历史 | E1 含 state/type；新状态字符串接受不证明服务端出现该状态 |
| 15 groups | describe offsets/members/state | V历史 | E1 已消费 group 的真实查询；全 KIP-848 epoch/rebalance 矩阵未验收 |
| 15 groups | delete | V历史 | E1 execute；复杂多 group 混合错误未全测 |
| 15 groups | delete-offsets | V历史 | E1/depth/full execute；所有 selector/授权/active-state 组合非全量 |
| 15 groups | reset-offsets / CSV import/export | V历史 | E1/depth 有真实 reset 与读回；active-group error/exit0 见上节；每种时间策略/多 group 故障不全部已验证 |
| 15 groups | validate-regex | V / G | 离线执行/结构化错误单测；源码对照确认 Java exit0；Rust/Java Pattern 方言仍不同 |
| 16 all-groups（groups） | list / consumer/share/streams/type/protocol filters | V历史 / T | E1 实际 Classic/Consumer/Share；Streams 空列表/过滤不能证明真实 Streams 成员和协议分类 |
| 17 share-groups | list | V历史 | E1 有实际 Share group |
| 17 share-groups | describe state/members/offsets | V历史 | E1 实际 Share 消费后查询；不是全部服务端版本 |
| 17 share-groups | delete | V历史 | E1 调用 execute；readback/混合失败深度不一致，不能提升为全量 |
| 17 share-groups | reset-offsets | V历史 / T | E1 有 earliest dry-run/execute；断言多为命令成功，需补消费/offset 读回和其他策略闭环 |
| 17 share-groups | delete-offsets | V历史 / T | E1 实际 execute；逐 topic state/失败/读回覆盖仍弱 |
| 18 streams-groups | list | V历史 / T | E1 明确为无真实 app 的空列表；已有列举请求，但活跃 Streams 分类未验收 |
| 18 streams-groups | describe state/members/offsets | T / S | codec/API89 v0/v1 路径存在；missing group/不支持 v0 的拒绝不是正向 describe；取决于服务端 API/协议 |
| 18 streams-groups | describe topology | T / S | decode v1/topology 结构仅代码/单元，未见 Kafka4.4 真 topology；“有 schema”不算真机支持 |
| 18 streams-groups | delete | T | 未见真实 Streams app 停机后 delete/读回 fixture |
| 18 streams-groups | reset-offsets | T | E1 missing group dry-run 生成计划；不是活跃 app 停止→reset→重启的处理状态验证 |
| 18 streams-groups | delete-offsets / delete internal topics | T | 已实现 API/offset/topic 路径，未见真实 Streams topology 状态闭环 |
| 19 streams-application-reset | preview/dry-run | V历史 | E1 有真实 input/intermediate topic 和计划输出，app 不是真实运行中的 Streams topology |
| 19 streams-application-reset | execute / inferred internal topic deletion | V历史 / T | E1 删除人为命名的 changelog 并检查消失；不是 reset 真 Streams state store 后重新处理 |
| 19 streams-application-reset | force active members / full reset strategies | T | 原生实现存在；未见真实 active topology/全策略/recovery 运行证据 |

### 配置、安全与迁移：入口 20–25

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 20 configs | describe topic/broker/default/group/logger/client metrics | V历史 / V | E1/E3/E5 查询和配置读回；非每个资源×auth×版本 |
| 20 configs | alter 普通 resource/default/logger | V | E1/E3；controller default broker 写入/读回，跨凭据隔离与错误拒绝 |
| 20 configs | describe quota / SCRAM | V历史 / S | broker E1；4.3.1 controller API48 未公布、API50 公布但实际拒绝（E3），不能写成 controller 查询成功 |
| 20 configs | alter quota / SCRAM | V | E1/E3；controller quota 写入，双SCRAM create→真实登录→delete→拒绝；不等于上述查询可用 |
| 21 offsets（get-offsets） | earliest/latest/timestamp、selectors | V历史 | E1 真数据；个别 partition 错误为行内错误，exit0 不是每行成功证明 |
| 21 offsets | max-timestamp / earliest-local / latest-tiered / earliest-pending-upload | T / S | 有原生 OffsetSpec/协议分支；未见实际分层存储/offload fixture，API 版本存在不证明真实 tiered 结果 |
| 22 acls | list | V | E4 broker/controller，新旧 codec 与真实授权拒绝/合法空结果；empty native 结果协议二次校验已修 |
| 22 acls | add | V | E4 USER/token/TwoPhaseCommit ACL CRUD、prefix/host/deny 的真实生产/token 效果；不证明 TwoPhaseCommit 事务执行 |
| 22 acls | remove preview/execute | V | E4 拒绝时 ACL 保持、混合结果 decode 单元另列；不会从未授权空结果启动删除 |
| 22 acls | producer/consumer shortcut + deny | T（官方参数规则已核对） | 原版明确禁止组合，项目同样拒绝；不是需要补“deny shortcut”的可实现缺陷 |
| 23 reassign | generate | V | E1/E3；controller 显式 broker input 的 cluster identity/RF 检查；不能用 controller topology 伪造 broker 数据 |
| 23 reassign | execute | V | E2/E3 实际跨 broker 迁移、rate/logdir、混合成功失败 |
| 23 reassign | verify | V | E2/E3 真实副本/ISR/物理目标目录/future replica；全部完成后才清 throttle |
| 23 reassign | cancel | V | E3 暂停目标后的真实 ongoing cancel，assignment 回原源；cleanup/offline broker 哨兵保留 |
| 23 reassign | list | V | E2/E3 实际 ongoing/空结果，含 controller failover/身份检查 |
| 24 delete-records | preview / execute 非负 offset | V历史 / G | E1 实际低水位路径；-1 缺口 G1；per-partition 错误 exit0 是待保留/对照的原版语义 |
| 25 leader-election | preferred | V | E2 preferred leader 实际变动；E1 单 broker smoke 不是此证明 |
| 25 leader-election | unclean | T / S | 参数与 FFI 存在；没有证据证明无 ISR 隔离场景的实际 unclean 选主及数据风险边界 |

### 集群、feature 与事务：入口 26–33

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 26 log-dirs | describe brokers/topics/capacity/replicas | V / G | E1/E3 真实物理目录/未来副本；空目录/错误目录输出 G3，正向非空查询不能覆盖它 |
| 27 api-versions（broker-api-versions） | broker 列举/指定 broker | V | E1/E5 实际授权/TLS/版本查询；未来-only/不存在 broker 选择策略非完整矩阵 |
| 28 cluster | id / cluster-id alias | V | E1/E3 broker/controller 实际 cluster ID；跨 cluster 输入拒绝有状态保持 |
| 28 cluster | list-endpoints（含 fenced） | V | E3 unregister 前后 fenced 注册集合真实变化，不能用只隐藏 fenced 冒充注销 |
| 28 cluster | api-versions | V历史 | 同 broker 协议查询复用；不等于 controller 的全部数据面 API 可用 |
| 28 cluster | unregister | V | E3 实际注册集合移除；auth/failover/旧版本外推有限 |
| 29 client-metrics | list | V历史 | E1 真实 resource 列举；不是 client telemetry/JMX 数值采集 |
| 29 client-metrics | describe | V历史 | E1 真实 subscription config 读回 |
| 29 client-metrics | alter / generate-name | V历史 | E1 配置 mutation 后读回；全 subscription matcher 边界未穷尽 |
| 29 client-metrics | delete | V历史 | E1 删除配置/资源；逐错误/权限矩阵非全部 |
| 30 features | describe / --node-id | V | E1/E3 broker/controller 实际 supported/finalized；node 是对应 endpoint，不代指 broker topology |
| 30 features | upgrade | V / T | E1/E3 真实 API 的 dry-run；不证明跨 release cluster finalized level 实际改变 |
| 30 features | downgrade | T / S | 有更新类型/unsafe/dry-run 代码；安全/不安全实际降级及拒绝闭环未见独立 evidence |
| 30 features | disable | T / S | 编码 UpdateFeatures 并检查结果；未见禁用 feature 后运行验证 |
| 30 features | version-mapping | V历史 / T | 本地 features_local 路径存在，普通 binary smoke；E10 仅 storage 专用官方差分不能移植；4.4-IV1/metadata32 尤其未真机验证 |
| 30 features | feature-dependencies | V历史 / T | 本地原生表存在；需单独和目标 release oracle 比对，不能自动继承 storage corpus 的结论 |
| 31 transactions | list | V历史 | E1 有事务 producer 后列举；版本过滤/所有 coordinator 故障未穷尽 |
| 31 transactions | describe | V历史 | E1 针对 transactional ID 的查询；不等于异常恢复成功 |
| 31 transactions | describe-producers | V历史 | E1 topic/partition/broker 查询；多 leader/迁移故障非全部 |
| 31 transactions | find-hanging | V历史 / T | E1 多为查询/header/空结果；未见真实 orphan/hanging transaction 检出并恢复 |
| 31 transactions | abort | T | WriteTxnMarkers 原生路由当前 partition leader，非 Unsupported 占位；未见隔离 open transaction→marker→read_committed/LSO 推进的真实验收 |
| 31 transactions | forceTerminateTransaction | T | 用相同 transactional.id init_transactions fencing；未见旧 producer 被真实 fence、事务终态与可见性闭环 |
| 32 metadata-quorum | describe status/replication | V | E3/E9 实际多 voter/observer/catchup；不是任意 Raft Fetch 都可当 consumer Fetch |
| 32 metadata-quorum | add-controller | V | E3/E9 实际成员变化、新格式目录 catchup/重启/多数派写入 |
| 32 metadata-quorum | remove-controller | V | E3 实际四 voter→三 voter；dry-run 不变另有检查 |
| 33 delegation-tokens | create | V / S | E3/E5 真 issuer token；token-authenticated session 的管理被真实拒绝。v3 owner/requester 与全部 server/auth 组合不全 |
| 33 delegation-tokens | describe | V / S | E5 实际 token ID/owner 可见；token session 拒绝不是未实现 |
| 33 delegation-tokens | renew | V | E5 issuer 驱动更新、随后真实 token 登录；不是普通 SCRAM 用户模拟 token |
| 33 delegation-tokens | expire | V | E5 issuer expire 后新连接拒绝；不承诺立即断开已存在的长连接 |

## 版本、endpoint 与永久差异

- Kafka3.6.2 旧 controller 的 DescribeCluster v1 能力拒绝已实际验证（E4）。
  不能从 broker CRUD 在 3.6 成功推断 controller bootstrap 同样可用。
- Kafka4.3.1 controller quota/SCRAM **写**与**查**的区别由 E3 证明。
  源码遗留的通用“routing not implemented”文字不等于这些已交付写操作仍是占位。
- Controller reassignment 的 broker-dependent 操作须显式 broker input；已有 E3
  hybrid 实现。单给 controller 地址的信息不足，与缺少整个动作实现不同。
- USER ACL 以实际协商 v3 为门槛，不再声称是“只有 Kafka4.4 才有”的资源；
  token ACL CRUD 不等于 token 身份的管理请求授权。
- Share/Streams API 协商和缺失 API 的明确失败是 S；只写了新 codec、future schema
  或出现 `versions::*_MAX` 不是对应 Kafka 版本真启动/真运行证据。
- Java reader/formatter/deserializer/assignor 任意类加载及 JVM sensors 属于 J。
  正则/locale/date、JKS、分页、socket/fetch、原生统计替代均是可原生实现或范围选择，
  不应混入“Rust 永远做不到”。本队列不继续扩张 locale/week 全历法实现。
- Connect 5 个入口、broker start/stop、run-class、JMX、Trogdor 和完整 metadata-shell
  合计 11 个是既定范围外产品。不能为了入口数量将其标成已支持或物理不可能。

## 后续验收优先顺序

1. 修复 G1/G2/G3，每项独立 commit；对官方输出/选择语义和真实 broker 数据核验。
   保留官方允许的 exit0，首先保证错误信息和状态真实。
2. G4/G5 明确传递能力：必要时新增原生 builder/socket/协议分页，或明确拒绝，
   不把接受参数误记成支持。G6 单独交付安全解析和真实 Java/keytool 资产差分。
3. 另行安排真实 Streams topology 停机/reset/重启、事务 orphan/abort/fencing 隔离 fixture；
   当前 T 不因新增测试函数或 wire codec 自动升级。
4. 父工作区整合证据、全量 master 回归和 CI 实际 run 结果。这里不更新旧总报告、
   发布状态、平台静态包或覆盖率，不将这次只读审计当成新一轮运行验收。
