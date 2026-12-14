# 兼容入口逐动作能力与证据审计

> 下方33入口矩阵保留上一轮冻结证据；当前源码实际识别39个兼容入口，新增六项见下表。
> 本次仅文档收口，不构建或重跑矩阵；远程CI、GSS musl/ARM真实运行仍T、待授权推送，最终source/MSRV归档收口中。

## 本轮证据收口（2026-12-14）

| 项目 | 已归档事实 | 仍保留的边界 |
|---|---|---|
| N04 OAuth | 主`fa92728`、fixture`19a49ee`/`dba27ee`；default/bundled各216正/136负、6项真实Java retriever oracle；修正5秒session独立刷新闭环两构建通过，见[最终证据](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md) | 两构建均未启native-gssapi；216/136与独立刷新分别归档，旧1秒session失败保留；非所有动作/服务端/任意Java provider |
| N04 GSSAPI | [真实KDC证据](../tests/fixtures/GSSAPI_KDC_NATIVE.md)：full、FILE cache、同PID client隔离/生命周期、`dd48256`续期及`9a1b12e`slow-KDC均已实际通过 | 有限冻结构建/场景；阻塞C调用未被强制中断，超时后仍可能产生KDC副作用，跨架构真实运行不由本地推断 |
| N06 charset | [173 canonical与有界资产](../tests/fixtures/JDK_CHARSETS.md)；[Windows事实](../tests/fixtures/windows-jis/README.md)`0ecb0b3`：Windows JDK21.0.4+7/Kafka4.4实际382条，父Linux同Auto算法测试另1 pass，日志`/tmp/kafka-closeout-windows-jis-test.log` | Linux原表/全量oracle基线为21.0.11，不能泛称跨版本全量等价；Windows Rust binary未验 |
| 本地检查点 | 父报告default650 passed/76 ignored，Windows定向测试另1 pass；Rust1.96 all-targets严格Clippy/fmt通过 | 仅该检查点，非本次文档提交后最终树全矩阵；ignored不计通过，不与其他构建计数相加 |
| 交付 | 历史source`39c281f`仍有独立归档证据 | 最新source/MSRV归档仍在收口；远程CI/musl/ARM真实运行待授权推送，不声称全绿或已发布 |

以下旧矩阵审计日期：2026-12-12。历史产品冻结点为 `a57cc57`，专项资产截至 `cb4877b`。
下述 V 引用已合入提交的真实本地验收，普通回归由父工作区实际执行。
新增 CI 仅确认配置已合入，未查询或证明本轮远程运行通过。v0.1.2 release
仍是旧代码，不包含这些主分支成果；当时普通回归为486 passed/0 failed/47 ignored（406 lib），不是当前最终树统计。
原始审计提交为 `3ec43f2`（开发提交 `dac8798`），其残差不代表当前实现。

## 口径

当前入口只读核对 [compatibility_command](../src/cli.rs) 实际为39个匹配项，包括
`kafka-e2e-latency.sh`，不是只数clap管理子命令；33是下方历史详细矩阵的规模。
名称存在不等于任意选项或动作已验收，新增六项分别引用自己的证据：

| 新增兼容名称 | 真实证据与边界 |
|---|---|
| kafka-metadata-shell | [原生shell](../tests/fixtures/METADATA_SHELL.md)，有限内置浏览/命令，不加载任意Java类 |
| kafka-jmx | [JMX](../tests/fixtures/JMX_NATIVE.md)，原生RMI/TLS查询指定场景，非任意远程Java对象执行 |
| kafka-server-stop | [OS进程操作](../tests/fixtures/SERVER_STOP_NATIVE.md)，不是启动broker或嵌入JVM |
| trogdor | [REST client](../tests/fixtures/TROGDOR_NATIVE.md)，agent/coordinator服务运行时仍为外部Java进程 |
| connect-internal-topics | [内部topic工具](../tests/fixtures/CONNECT_INTERNAL_TOPICS.md)，有限Connect管理行为，不运行Connect worker |
| connect-plugin-path | [插件路径工具](../tests/fixtures/CONNECT_PLUGIN_PATH.md)，有限扫描/manifest操作，不加载任意插件类 |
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

## 原审计缺口收口与剩余事项

| 原 ID | 已合入 master | 真实本地证据与准确边界 |
|---|---|---|
| G1 | `58ae9f5` | E13；-1 截至 high watermark 后 earliest/latest 由 [0,3] 变 [3,3]，原版独立读回一致；-2 拒绝，混合逐分区错误保留官方 exit0 |
| G2 | `9ae9a6c` | E14；真实 RF2/ISR2、三个有数据 topic、八次 native/original 调用，整串匹配、逗号并集、空格/引号规范化和无匹配均核验实际 Fetch 选择 |
| G3 | `d2db311` | E15；真实双目录空/非空与代理故障；API35 v1–v4，空目录/失败目录保留、目录错误可 exit0，顶层错误/截断/掉线非零且无空成功 |
| G4 | `72bb81e` | E16；真实 ShareFetch MaxBytes 及 strace 成功 SO_RCVBUF 调用，三组 native/original 各消费20条；不是只读取 builder 值 |
| G5 | guard `2d5e6c3` → 分页 `8826325`（开发 `e49b00e`） | E17；显式 limit 走 Rust API75 v0，完整遍历 cursor；Kafka4.3.1 limit1/2 请求数7/4、Java limit1为7，实际3.6.2明确 Unsupported且零API75请求 |
| G6 | `d204a2d`、`0f79985` | E18；真正原生 JKS v1/v2 解析及内存 TLS identity，真实 broker 的 TLS/mTLS/RSA/EC/Unicode 密码正反向；旧 JKS audit 是历史风险审计，已非 loader 缺失 |
| G7 | `93136ab`（开发 `ef4c2df`） | 五类decoder帮助已修正，真实新binary `--help`对五flag/描述断言；E27的四类key/value内置decoder帮助也有真实断言 |

G1/G2 官方源码依据固定在 Apache Kafka
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace` 的 RecordsToDelete /
DeleteRecordsCommand / TopicFilter；真实运行证据另见 E13/E14，源码不代替运行。
Java-only插件/sensors、任意locale/完整历法、未验证版本和服务端限制继续保留。
经典 streams-application-reset 已合入 `e3e6d40` / `2d3af7d`（E21），下表按已交付证据更新。

### 错误输出与 exit 0：必须分别处理

| 路径 | 当前行为 | 审计判定 |
|---|---|---|
| groups reset-offsets | active group 放入 group_errors；`write_reset_rows` 在表格/JSON/CSV 输出错误后仍可能 Ok | 原版 ConsumerGroupCommand 对 active group 也是 printError 后返回空计划。记录自动化风险，不能未经 oracle 判定就改成不兼容的非零 |
| groups validate-regex | invalid regex 输出 valid=false，但函数返回输出成功 | 原版 validateRegex 捕获 PatternSyntaxException 后打印而不 exit；不是“伪实现”。剩余是 Rust regex 与 Java Pattern 方言差异 |
| delete-records | per-partition errors 保存在 MutationRow，`write_mutation_rows` 本身不转 Partial | 原版逐 partition catch 后打印错误，也可正常退出。须让错误可见，不能因 exit 0 断言每个分区删除成功；与 G1 无关 |
| Streams reset / topology | `write_streams_reset_rows`、`write_streams_topologies` 可以打印 errors 后 Ok | 自动化调用须检查 errors。E19 已补真实 Streams group/状态恢复及逐分区错误差分；经典 streams-application-reset 策略/force 已由 E21 单独验收 |
| offsets / log-dirs | 查询行内错误不自动转进程失败；G3 已保留错误目录并区分顶层失败 | “错误可作为查询数据返回”与“错误被丢弃”必须分开；E15 已修复信息丢失，不能把官方目录错误 exit0 改称失败退出缺陷 |
| api-versions --broker 不存在 | `a89a16e`明确拒绝缺失的显式broker选择 | E26真实broker1/缺失999已验收；原生扩展契约，不再是空成功残差 |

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
| E5 | [鉴权矩阵](../tests/fixtures/kafka-auth/README.md)、[mTLS](../tests/fixtures/kafka-mtls/README.md)、[token](../tests/fixtures/kafka-token/README.md)、[token+mTLS](../tests/fixtures/kafka-token/TOKEN_MTLS.md)、[controller token](../tests/fixtures/kafka-token/CONTROLLER_TOKEN.md)、[OAuth最终闭环](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md)、[GSS KDC/续期/slow](../tests/fixtures/GSSAPI_KDC_NATIVE.md)。仅各自冻结构建/场景，OAuth feature-off不移作GSS-enabled验收；非所有动作鉴权笛卡尔积 |
| E6 | [Share completion](../tests/fixtures/SHARE_COMPLETION_ACL.md)、[fixture](../scripts/test-share-completion.py)、[多 broker partial](../scripts/test-share-partial.py)：真实 broker/frame proxy 下 sync/async/auto、延迟/丢包/ACL、退出 drain、逐 partition 两成功一失败；不能推广成全部 Share 版本兼容 |
| E7 | [Replica faults](../tests/fixtures/REPLICA_FAULTS.md)、[真实 proxy fixture](../tests/fixtures/verify_replica_faults.py)：实际 RF2/ISR2 磁盘数据，offset/有效 CRC 差异、畸形 magic/length/overflow、错误退出和清理；原版 offset JVM 关闭挂起的强制清理单独披露 |
| E8 | [Offline README](../tests/fixtures/README.offline.md)、[官方验证](../tests/fixtures/verify_offline.py)：二进制 checkpoint 官方 reader、三种 format 真启动、SCRAM；不是仅检查文件存在 |
| E9 | [storage quorum](../tests/fixtures/verify_storage_quorum.py)：三 controller 同 voter bootstrap、独立 broker、observer/voter 加入和重启、依赖新 voter 的多数派实际写入；对应 9febc43 |
| E10 | [storage mapping oracle](../tests/fixtures/verify_storage_mapping.py)、[空 PATH corpus 测试](../tests/storage_mapping.rs)：Kafka 4.3.1 映射/依赖/streams.version 默认值；对应 0f9c5a4。不能用它验证另一个 `features_local` 实现的全部未来版本 |
| E11 | [legacy oracle](../tests/fixtures/verify_legacy.py)、[版本 oracle](../tests/fixtures/verify_decoder_matrix.py)、[decoder corpus](../tests/decoder_versions.rs)：magic0/1 压缩/损坏、`e215791`扩为94官方record/version cases加一个schema-only，384正常/截断/未知/legacy/Share检查及32次原版Share输出比较；不能把 schema-only 当官方类差分 |
| E12 | [Perf audit](../tests/fixtures/PERF_NATIVE_AUDIT.md)、[date oracle](../tests/perf_date_java_integration.rs)、[real perf](../tests/fixtures/verify_perf_native.py)：既有七时区1456 date差分（扩展33,280见E29），真实 native/Java 各 producer/consumer，200 条/6400 payload bytes；`ec01937`追加全部SDK numeric快照实际208/314字段；不包含任意locale/完整历法（US周字段见E29），也不证明Share fetch/socket参数有效 |
| E13 | [DeleteRecords sentinel](../tests/fixtures/DELETE_RECORDS_SENTINEL.md)、[真实 oracle fixture](../tests/fixtures/verify_delete_records.py)：真实数据、低水位读回、预览不变、非法负数与混合逐分区错误 |
| E14 | [Replica topic selection](../tests/fixtures/REPLICA_TOPIC_SELECTION.md)：双 broker 实际 Fetch 选择、物理 RF2 数据、官方全串匹配/规范化差分 |
| E15 | [Log dirs acceptance](../tests/fixtures/LOG_DIRS_ACCEPTANCE.md)、[fixture](../tests/fixtures/verify_log_dirs.py)：真实双目录/消息，原版响应差分与顶层/传输故障 |
| E16 | [Share perf options](../tests/fixtures/SHARE_PERF_OPTIONS.md)、[fixture](../tests/fixtures/verify_share_perf_options.py)：真实 MaxBytes、成功 setsockopt 和消费；内核可能加倍/限制缓冲，KIP-74 首批可超过 fetch 上限 |
| E17 | [Topic partition limit](../tests/fixtures/TOPIC_PARTITION_LIMIT.md)、[fixture](../tests/fixtures/verify_topic_partition_limit.py)：真实4.3.1完整分页/默认结果差分、实际3.6.2拒绝、故障cursor/截断/超大数组/授权和总timeout；显式limit才走fallback |
| E18 | [Native JKS](../tests/fixtures/kafka-jks/README.md)、[wrapper](../tests/kafka_jks_integration.rs)：官方 Java 生成 genuine JKS，真实 TLS/mTLS 数据/协议路径，有限格式/算法/大小边界；Java仅测试oracle |
| E19 | [Streams recovery](../tests/fixtures/STREAMS_RECOVERY.md)、[wrapper](../tests/kafka_streams_recovery_integration.rs)：`433b210`/`7f43b18`/`1237c7b`，真实4.3.1 Streams协议应用、任务/成员/offset、changelog恢复与reset重放/内部topic重建；API89 v1图仍未真机验证 |
| E20 | [Transactions recovery](../tests/fixtures/TRANSACTIONS_RECOVERY.md)、[wrapper](../tests/kafka_transactions_recovery_integration.rs)：`35d2a0b`/`0835a96`，实际open事务、marker abort、存活producer fencing、coordinator丢失后的orphan与read_committed/LSO恢复；API65/66断连不再假报hanging |
| E21 | [Classic Streams reset](../tests/fixtures/CLASSIC_STREAMS_RESET.md)、[wrapper](../tests/kafka_classic_streams_reset_integration.rs)：`e3e6d40`/`2d3af7d`；15组真实策略、全CSV scope拒绝零offset/topic副作用、三partition assignment后stale force四组合；allowlist/force/CSV重复与负值安全差异明确披露 |

| E22 | [活跃all-groups](../tests/fixtures/STREAMS_RECOVERY.md)：`a6f51f3`，真实Classic/Consumer/Share/Stable Streams同时存活，13组native/Java type/protocol/shortcut查询精确group集合；不是空列表或借另一入口验收 |
| E23 | [Share offsets](../tests/fixtures/SHARE_GROUP_OFFSETS.md)：`937af00`，4.3.1实际earliest/latest/datetime/all-topics四策略与offset删除、active/非法输入状态保持、确认后不重投/earliest重放/latest不重放；4.4追加目标独立见E30，不能移用4.3 oracle |
| E24 | [真实tiered](../tests/fixtures/TIERED_OFFSETS.md)：`7232b93`，160条实际上传/本地段驱逐、六种OffsetSpec与GetOffsetShell一致、Rust消费record0证明remote read；broker测试插件不进入CLI运行时 |
| E25 | [unclean election](../tests/fixtures/UNCLEAN_ELECTION.md)：产品`0ed4ba5`/fixture`17acef6`，4.3.1 RF2失去ISR/leader=-1，显式选主后leader2/ISR[2]/LEO2→1，full+exact通过并清理；修真实non-null NO_ERROR误报Success |
| E26 | [broker selector](../tests/fixtures/UNCLEAN_ELECTION.md)、[多broker脚本](../scripts/test-multi-broker.sh)：`a89a16e`正向broker1真API、missing999明确拒绝；这是原生扩展参数契约，不据空列表判全部API不支持 |
| E27 | [内置decoder](../tests/fixtures/DUMP_BUILTIN_DECODERS.md)、[空PATH测试](../tests/dump_builtin_decoders.rs)：产品`883d490`/fixture`695b143`（开发`75ba3c3`/`b711414`）；四种官方类、77实际4.3.1/3.6.2 cases含压缩、数值/尾字节/短输入/UTF-8；显式null及raw数组显示差异保留，不加载Java类 |
| E28 | [4.4 topology](../tests/fixtures/STREAMS_TOPOLOGY_V1.md)：`0c7aea0`，官方archive SHA512核验、实际API89 v1完整11节点图对Java/DSL全字段比较，停app图仍可查/重启续处理；InMemory插件不证明broker重启/故障转移持久，4.3仍Unsupported |
| E29 | [有界US日期](../tests/fixtures/PERF_DATE_COMPAT.md)：`d2cda24`（开发`124611f`），Y/w/W/F/G/L固定Locale.US周规则，33,280真实Java差分/八时区/year10000；前1583含BCE/混合历法拒绝，前1900地域时区拒绝、固定UTC/GMT可用；非任意locale/CLDR/所有tzdata或全Java时间范围 |
| E30 | [Share4.4扩展](../tests/fixtures/SHARE_GROUP_OFFSETS_44.md)：`f11ae47`（开发`e42b3e4`），六组追加目标/双向CSV roundtrip、真实Classic commit8导出后初始化absent Share，preview不创建、execute读回8/首次仅offset8；缺offset原生严格拒绝vsJava默认0/clamp差异保留；coordinator/KIP848/多topic/权限仅留有限验证边界，不新增任务 |
| E31 | [Features独立验收](../tests/fixtures/FEATURES_CATALOG_AUDIT.md)：产品`16953f0`，fixture`c9268a3`/`cac9506`；78双版本FeatureCommand差分+8负例，12项真实safe/unsafe downgrade、upgrade、disable、恢复/拒绝后Java finalized读回；metadata30→29服务端拒绝不变，4.3实验31与4.4生产31..33/实验34分列，不承诺metadata普遍可逆 |
| E32 | [最终本地交付](NATIVE_DELIVERY_39c281f.md)：source`39c281f`，690 tracked/497 vendor全量匹配、native/bundled解包metadata包内路径验证；实际Rust1.88 native check/debug，33aliases及191包/412许可项过；不是新release/bundled/musl或全版本运行证明 |

原审计只读复核还找到既有运行日志。以下为日志文件名和 SHA256，不提交日志/机器路径，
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

## 历史33入口逐动作矩阵

下面 CLI 名称均对应 `kafka-<原版名称>.sh`；console 原版名在入口列单独标出。
每行 V 都受证据索引和行内限制约束；混合标记表示已验证部分与残差同时存在。

### Topic、数据与性能：入口 1–11

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 1 topics | list | V历史 | E1；常用 name/internal 过滤，不是全 Java regex |
| 1 topics | describe | V / S | E1/E2/E17；显式limit实际API75分页、cursor完整遍历；旧/未知版本明确Unsupported，默认仍librdkafka |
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
| 8 consumer-perf-test | fetch/socket 参数、metrics/date | V / G / J | classic fetch/socket 确实写 native config；E12/E29 固定US日期/真实native完整numeric快照通过；任意locale/全历法/regex和Java sensors有边界 |
| 9 share-consume（console-share-consumer） | accept/release/reject、formatter、timeout | V历史 / V / S / J | E1 的消费与 E6/E5 授权拒绝；需要服务端 Share 能力；任意 Java 插件不支持 |
| 10 share-consumer-perf-test | 多 consumer、周期/逐 consumer/summary、date | V历史 / V | E1 的 live Share；date与E29同一有界US formatter，不能称本轮重新运行全部Share perf |
| 10 share-consumer-perf-test | fetch/socket 参数、metrics | V / J | E16 fetch/socket实际请求和setsockopt；现有 krafka connection metrics 是 native，非 Java/librdkafka sensor |
| 11 verifiable-share-consumer | Sync | V | E6；真实 commit、部分成功与失败单独事件 |
| 11 verifiable-share-consumer | Async / Auto | V | E6；有界队列、真实回调、超时/ACL/drain、两 broker 部分成功；已不再是 commit_sync 伪异步 |
| 11 verifiable-share-consumer | renew/ack pattern、reset/verbose | V历史 / T | E1/E6 部分路径；每种 pattern 与服务端 Share 版本的全组合未证明 |

### 离线与副本：入口 12–14

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 12 replica-verification | 正常 RF2 / lag / 掉队恢复 | V | E2/E7 实际数据；不是单元构造 batches |
| 12 replica-verification | offset/CRC mismatch、畸形帧/退出 | V | E7；offset Rust exit1；CRC 报警继续；原版 JVM oracle 强制清理有单独标记 |
| 12 replica-verification | topics-include | V / G | E14真实RF2完整选择差分；Rust/Java regex全方言仍有边界 |
| 13 dump-log | magic2 `.log`、压缩、CRC、截断/未知 | V | E8/E11；gzip/Snappy/LZ4/Zstd 代表性 fixture，不是所有 Kafka 未来 batch version |
| 13 dump-log | magic0/1 原始/压缩日志 | V | E11 官方旧格式 corpus 正常/损坏；不要求 JVM 运行时 |
| 13 dump-log | offsets / transaction / cluster / remote / share decoder | V / T | E8/E11：扩展矩阵含六类group Share和两类state Share，各rich/default、tombstone及损坏边界；未来/未覆盖类型版本仍须显式失败 |
| 13 dump-log | index/timeindex/txnindex、producer snapshot、KRaft snapshot/control | V / T | E8/E11 指定版本/corpus；未知 snapshot/record 版本拒绝；不能称所有版本已验证 |
| 13 dump-log | 内置key/value decoder / 任意类 | V / J | E27实际String/Integer/Long/Default（raw bytes）和旧包名/短名；显式null、确定性raw数组与Java打印不同；任意Java类不加载 |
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
| 15 groups | delete-offsets | V / T | E19真实classic consumer active/inactive与Java逐partition差分；所有selector/授权/active-state组合非全量 |
| 15 groups | reset-offsets / CSV import/export | V历史 | E1/depth 有真实 reset 与读回；active-group error/exit0 见上节；每种时间策略/多group故障不全部已验证 |
| 15 groups | validate-regex | V / G | 离线执行/结构化错误单测；源码对照确认 Java exit0；Rust/Java Pattern 方言仍不同 |
| 16 all-groups（groups） | list / consumer/share/streams/type/protocol filters | V | E22真实四类型同时活跃、13组原版查询精确集合对照；不推广所有版本/权限 |
| 17 share-groups | list | V历史 | E1 有实际 Share group |
| 17 share-groups | describe state/members/offsets | V历史 | E1 实际 Share 消费后查询；不是全部服务端版本 |
| 17 share-groups | delete | V历史 | E1 调用 execute；readback/混合失败深度不一致，不能提升为全量 |
| 17 share-groups | reset-offsets | V / T | E23四组4.3原版支持策略，真实start-offset读回/消费重放/active和非法输入无offset/topic副作用；E30补4.4六组追加目标/CSV/真实初始化；非所有权限/故障组合 |
| 17 share-groups | delete-offsets | V / T | E23真实inactive offset状态移除、active拒绝、native preview不变，原版行内错误exit0；多topic部分失败/更多版本仍未穷尽 |
| 18 streams-groups | list | V | E19真实Streams协议应用的Stable/Empty、list和成员 |
| 18 streams-groups | describe state/members/offsets | V / S | E19实际4.3.1 API89 v0成员/process/task/commit与lag读回；其他版本未推广 |
| 18 streams-groups | describe topology | V / S / T | E28真实4.4/v1 11节点完整图对Java/DSL一致、停app/重启续处理；4.3明确Unsupported；缺插件/broker重启持久性/其他版本未验收 |
| 18 streams-groups | delete | V | E19真实应用停机后删除group/内部topics并读回，用户输入输出topics保留 |
| 18 streams-groups | reset-offsets | V / T | E19停止→earliest reset→实际内部topics删除→重启重放输出；全时间策略未穷尽 |
| 18 streams-groups | delete-offsets / delete internal topics | V | E19真实active拒绝/inactive删除、offset读回及内部topics消失重建；逐分区错误exit0与Java一致 |
| 19 streams-application-reset | preview/dry-run | V | E21 15组native/Java策略、真实commit/低水位/timestamp；dry-run保留offset/topic，force另见下行 |
| 19 streams-application-reset | execute / inferred internal topic deletion | V / T | E21实际offset读回、仅允许内部topic删除、CSV完整scope非法时零offset/topic副作用；真实Streams状态恢复由不同入口E19证明，不能混同 |
| 19 streams-application-reset | force active members / full reset strategies | V / T | E21 15组真实策略及native/Java dry-run/execute四组stale force；force dry-run也驱逐成员；不能推广成全部版本/任意拓扑恢复 |

### 配置、安全与迁移：入口 20–25

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 20 configs | describe topic/broker/default/group/logger/client metrics | V历史 / V | E1/E3/E5 查询和配置读回；非每个资源×auth×版本 |
| 20 configs | alter 普通 resource/default/logger | V | E1/E3；controller default broker 写入/读回，跨凭据隔离与错误拒绝 |
| 20 configs | describe quota / SCRAM | V历史 / S | broker E1；4.3.1 controller API48 未公布、API50 公布但实际拒绝（E3），不能写成 controller 查询成功 |
| 20 configs | alter quota / SCRAM | V | E1/E3；controller quota 写入，双SCRAM create→真实登录→delete→拒绝；不等于上述查询可用 |
| 21 offsets（get-offsets） | earliest/latest/timestamp、selectors | V历史 | E1 真数据；个别 partition 错误为行内错误，exit0 不是每行成功证明 |
| 21 offsets | max-timestamp / earliest-local / latest-tiered / earliest-pending-upload | V / S / T | E24实际4.3.1 offload/local eviction/remote read、六种offset与Java一致；fs测试插件，不外推云鉴权/remote故障/多broker迁移 |
| 22 acls | list | V | E4 broker/controller，新旧 codec 与真实授权拒绝/合法空结果；empty native 结果协议二次校验已修 |
| 22 acls | add | V | E4 USER/token/TwoPhaseCommit ACL CRUD、prefix/host/deny 的真实生产/token 效果；不证明 TwoPhaseCommit 事务执行 |
| 22 acls | remove preview/execute | V | E4 拒绝时 ACL 保持、混合结果 decode 单元另列；不会从未授权空结果启动删除 |
| 22 acls | producer/consumer shortcut + deny | T（官方参数规则已核对） | 原版明确禁止组合，项目同样拒绝；不是需要补“deny shortcut”的可实现缺陷 |
| 23 reassign | generate | V | E1/E3；controller 显式 broker input 的 cluster identity/RF 检查；不能用 controller topology 伪造 broker 数据 |
| 23 reassign | execute | V | E2/E3 实际跨 broker 迁移、rate/logdir、混合成功失败 |
| 23 reassign | verify | V | E2/E3 真实副本/ISR/物理目标目录/future replica；全部完成后才清 throttle |
| 23 reassign | cancel | V | E3 暂停目标后的真实 ongoing cancel，assignment 回原源；cleanup/offline broker 哨兵保留 |
| 23 reassign | list | V | E2/E3 实际 ongoing/空结果，含 controller failover/身份检查 |
| 24 delete-records | preview / execute 非负 offset | V | E13实际-1 highwater、非负offset与混合失败；per-partition错误exit0与原版一致 |
| 25 leader-election | preferred | V | E2 preferred leader 实际变动；E1 单 broker smoke 不是此证明 |
| 25 leader-election | unclean | V / S / T | E25真实RF2失ISR、leader=-1→2/ISR[2]，LEO2→1数据丢失读回；4.3.1 plaintext指定故障序，不外推全部权限/版本 |

### 集群、feature 与事务：入口 26–33

| # / 入口 | 动作或模式 | 状态 | 证据与准确边界 |
|---|---|---|---|
| 26 log-dirs | describe brokers/topics/capacity/replicas | V | E1/E3/E15真实物理目录/未来副本、空目录和错误目录；顶层/传输失败非零，目录错误保留官方exit0 |
| 27 api-versions（broker-api-versions） | broker 列举/指定 broker | V | E1/E5 实际授权/TLS/版本查询；未来-only范围仍非完整矩阵；E26显式不存在broker现已明确拒绝 |
| 28 cluster | id / cluster-id alias | V | E1/E3 broker/controller 实际 cluster ID；跨 cluster 输入拒绝有状态保持 |
| 28 cluster | list-endpoints（含 fenced） | V | E3 unregister 前后 fenced 注册集合真实变化，不能用只隐藏 fenced 冒充注销 |
| 28 cluster | api-versions | V历史 | 同 broker 协议查询复用；不等于 controller 的全部数据面 API 可用 |
| 28 cluster | unregister | V | E3 实际注册集合移除；auth/failover/旧版本外推有限 |
| 29 client-metrics | list | V历史 | E1 真实 resource 列举；不是 client telemetry/JMX 数值采集 |
| 29 client-metrics | describe | V历史 | E1 真实 subscription config 读回 |
| 29 client-metrics | alter / generate-name | V历史 | E1 配置 mutation 后读回；全 subscription matcher 边界未穷尽 |
| 29 client-metrics | delete | V历史 | E1 删除配置/资源；逐错误/权限矩阵非全部 |
| 30 features | describe / --node-id | V | E1/E3 broker/controller 实际 supported/finalized；node 是对应 endpoint，不代指 broker topology |
| 30 features | upgrade | V（有界） | E31真实streams.version 0→1并由Java读回；不外推跨release所有feature组合 |
| 30 features | downgrade | V / S | E31 safe/unsafe streams.version 1→0及恢复；metadata30→29服务端拒绝且全部级别不变，不承诺metadata可逆 |
| 30 features | disable | V（有界） | E31实际置0、Java读回并恢复；不外推有活跃应用/所有feature组合 |
| 30 features | version-mapping | V（版本化） | E31独立78查询/8负例；4.3生产<=30共享规则，4.4生产31..33窄overlay，34仅显式实验查询；默认仍固定4.3-IV0 |
| 30 features | feature-dependencies | V（版本化） | E31独立FeatureCommand及空PATH corpus，保留顺序/重复；4.4 share2实际合法，不凭旧JAR否定新版本 |
| 31 transactions | list | V / T | E20实际open事务及Java coordinator所有权；版本过滤/所有故障未穷尽 |
| 31 transactions | describe | V | E20实际Ongoing→终态及Java读回；不外推所有版本 |
| 31 transactions | describe-producers | V / T | E20实际producer/startoffset定位；多leader/迁移故障非全部 |
| 31 transactions | find-hanging | V | E20真实coordinator失去所有权的orphan检出→恢复→空；API65/66断连非零不假报 |
| 31 transactions | abort | V | E20真实open transaction→WriteTxnMarkers→LSO推进；read_committed隐藏aborted payload，非法offset不改变open状态 |
| 31 transactions | forceTerminateTransaction | V | E20存活Rust producer真实fenced非零，epoch/终态和read_committed读回；不是missing-ID测试 |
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
  正则/locale/date等仍可原生实现或作范围选择；JKS、分页、socket/fetch已有上述有限范围实测，
  不应混入“Rust 永远做不到”。E29已验证固定Locale.US周字段；任意locale/完整历法不宣称完成。
- 历史范围外11项中六项现有有限原生入口，见顶部独立证据；仍无兼容入口的是
  Connect distributed/standalone/mirror-maker、broker start和run-class共五项。
  原生JMX/REST/shell工具不代表完整JVM服务或任意Java插件可在Rust进程运行。

## 当前测试清单与后续验收

当前 master 存在普通 CLI/offline/legacy/decoder/storage-mapping/topic-limit 与
auth-config/secret-redaction 测试，以及 Kafka3/4/depth/full、controller token、
mTLS/token/JKS、Share completion/partial/perf-options、replica faults、perf-date/native、
DeleteRecords、log-dirs、topic-pagination、Streams/transactions recovery、classic Streams reset、Share offsets、tiered offsets、4.4 topology/Share extended集成wrapper，以及dump_help/dump_builtin_decoders与扩展US日期oracle。
文件存在不代表执行通过；ignored wrapper需实际启动对应fixture。历史父工作区在旧产品冻结后执行
`cargo test --locked --all-features --lib --tests`：486 passed/0 failed/47 ignored，其中406 lib。
47项不是本次普通命令的通过票；各专项真实场景以独立冻结证据为准，不相加推算覆盖率。

1. E21经典Streams reset已交付；internal allowlist保留安全差异：原版Java先commit再拒绝，
   Rust提前验证且拒绝时零offset/topic副作用。force在计划验证前驱逐成员，
   因此force dry-run/非法计划不保证成员不变；重复CSV/负offset原生拒绝与Java last-wins/clamp也不同。
2. G7、Share corpus、四类内置decoder、固定US日期、all-groups、Share4.3 offsets、tiered、unclean和4.4 topology已按上述有限场景收口。
   日期US周字段由E29、4.4 Share扩展由E30、features独立oracle/实际level改变由E31有限验收；
   Java/Rust regex、locale全历法与尚未验证版本/权限组合继续明确边界。
   经典reset已有E21有限策略/force实测，但不把E19的Streams协议应用恢复移作经典入口全拓扑证明。
3. 对新增CI，仅确认配置提交：G1 `4951425`、G3 `ec8d169`、
   G4 `adf131b`/`b176f3b`、G5 `26a549f`、JKS `704be88`、
   transactions `c115af3`、Streams `981cdf7`、经典reset `e9db915`、Share offsets `e4e5f86`、4.4 topology/archive核验 `d248793`、4.4 Share `5afa59c`；本审计没有本轮远程run结果。
4. 上述486普通测试、Clippy/fmt与E32仅属于历史交付；最新OAuth/GSS/charset收口见顶部。
   最新source/MSRV归档仍在收口，远程CI/musl/ARM真实运行待授权推送；
   不以历史包、CI配置或已有本地fixture声称最新树全绿或已发布。
