# kafka-cli 与 Apache Kafka 原版工具功能对比报告

> 下文保留上一轮冻结证据与详细矩阵；当前源码实际识别39个兼容入口。
> 本轮收口事实见下节及[证据审计](CAPABILITY_EVIDENCE_AUDIT.md)，旧测试数/产品范围不是最新树结论。
> §11逐字保留历史原文；远程CI、GSS musl/ARM真实运行仍T、待授权推送，最新source/MSRV归档仍在收口，未据此宣称全绿或已发布。

## 本轮文档收口（2026-12-14）

- OAuth：主`fa92728`、fixture`19a49ee`/`dba27ee`，default/bundled各216正/136负及六项Java retriever oracle；修正5秒session的独立刷新、实际过期拒绝、关闭与恢复两构建均通过。两构建均未启native-gssapi，旧1秒session新旧失败对照保留，见[冻结证据](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md)。
- GSSAPI：full、FILE cache、同PID client隔离/生命周期、`dd48256`真实续期与`9a1b12e`slow-KDC均已通过，见[KDC证据](../tests/fixtures/GSSAPI_KDC_NATIVE.md)。不声称强制中断阻塞C调用或超时后零KDC副作用，不外推所有平台/etype/服务端策略。
- Charset：173 canonical原生路径与有界资产验收见[JDK证据](../tests/fixtures/JDK_CHARSETS.md)。`0ecb0b3`冻结Windows JDK21.0.4+7/Kafka4.4实际382条事实，父Linux同Auto算法另1 pass（`/tmp/kafka-closeout-windows-jis-test.log`）；[Windows边界](../tests/fixtures/windows-jis/README.md)明确Windows Rust binary未验、Linux21.0.11旧全量基线不等于跨版本全量等价。
- 父default650 passed/76 ignored、Windows另1 pass及Rust1.96 all-targets严格Clippy/fmt只是已报告检查点，不是本次文档后的最终树验收。最新source/MSRV归档仍在收口；远程CI、musl与ARM真实运行待授权推送。本次仅文档，不构建、不发布。

## v0.2.0 发行基线补充

本轮发布修复增加console consumer的有限超时连接确认/同预算重连，以及Share pending ack期间的
持久SIGINT监听。发布前普通回归490 passed/0 failed/47 ignored（407 lib），严格Clippy/fmt通过；
default/bundled真实socket、健康空topic与zero边界均有独立验证。旧`39c281f` native debug归档
是历史审计，不是v0.2.0优化产物；正式三平台包与源码以该tag的Release工作流验证和校验和为准。

## 历史能力修订（2026-12-12）

产品代码基准为 `a57cc57`，专项资产截至 `cb4877b`，包括原生 API75 分页 `8826325`
（开发提交 `e49b00e`，CI配置 `26a549f`）及经典 Streams reset
`e3e6d40` / `2d3af7d`，以及features共享目录修复`16953f0`。专项以各冻结fixture结果为准，父工作区另已执行普通回归。
**真实本地证据、仅已配置的 CI、已发布二进制是三种不同状态**：
v0.1.2 release为旧代码，不包含这些实现。当时普通回归486 passed/0 failed/47 ignored（406 lib），
不沿用旧400测试、352 library或约80%覆盖率作为当前结果。

详细逐动作分级与复现资产见 [CAPABILITY_EVIDENCE_AUDIT.md](CAPABILITY_EVIDENCE_AUDIT.md)。
其中 V 仅限已归档版本/场景，T 为实现未验证，G 为可实现缺口，S 为服务端限制，
J 为 JVM-only 差异；协议/schema支持不等于真实运行验收。§11保留历史变更及当时统计，
不能用历史残差描述否定当前实现，也不能将旧CI结果移用于新提交。

| 能力组 | 已合入实现与真实本地证据 | 保留边界 |
|---|---|---|
| Topics | `2d5e6c3` guard后由`8826325`实现显式limit的API75 v0分页，4.3.1完整cursor/字段差分，真实3.6.2拒绝 | 默认路径仍librdkafka；旧/未知版本明确Unsupported；不证明所有版本/权限组合 |
| DeleteRecords / replica / log dirs | `58ae9f5` -1 highwater；`9ae9a6c`全串topic规范化；`d2db311`空/失败目录与顶层故障；均有真实数据+原版/帧代理证据 | 逐partition/目录错误可按原版exit0，须检查行内错误；Rust/Java regex全方言仍不同 |
| Groups / Streams / transactions | 真实Streams恢复/经典reset/事务abort-fencing-orphan；`a6f51f3`四活跃类型13组all-groups差分，`937af00`真实Share4.3 offset闭环；`0c7aea0`真实4.4 API89 v1完整11节点图 | `f11ae47`补Share4.4追加目标/CSV/初始化；4.3完整图Unsupported；内存插件不证明broker重启持久；保留reset安全差异 |
| Controller / quorum / reassignment | 独立controller安全/切换、四voter增删、broker输入身份隔离、真实跨broker/logdir迁移与重启；见审计E3/E9 | broker-dependent操作需显式broker输入；4.3.1 controller API48缺失，API50公布但实际拒绝查询 |
| ACL / auth | 协议fallback、mTLS/token与原生内存身份；后续OAuth双216/136与独立刷新、GSS full/FILE/同PID/续期/slow均有指定真实证据，见顶部 | 机制/构建/场景分别归档；非任意Java provider或全动作鉴权笛卡尔积 |
| Share / performance | 真async/多broker部分结果；`72bb81e`真实fetch/socket；`ec01937`实际native numeric快照208/314字段；`d2cda24`（开发`124611f`）固定Locale.US日期33,280 Java差分/八时区 | 不等价任意locale/全历法/所有tzdata；Java-only sensors不伪造；Share native connection指标不冒充librdkafka指标 |
| Storage / dump-log | 真checkpoint/官方reader/启动/SCRAM/quorum/mapping；`93136ab`帮助修正；`e215791`94官方+1 source-derived/384 checks；`883d490`/`695b143`四类内置key/value decoder及77官方cases | 有限release/schema/字节组合；raw数组/显式null显示不同；任意Java类不加载，source-derived不冒充JAR oracle |
| tiered / unclean / broker选择 | `7232b93`实际offload/local eviction/remote read六spec差分；`0ed4ba5`/`17acef6`RF2 unclean真LEO2→1/leader2/ISR[2]；`a89a16e`missing broker拒绝 | 指定4.3.1 fixture，非全部云存储/安全/故障组合 |
| CI / 发布 | 专项fixture及交付检查配置与历史native交付证据存在 | 旧486测试属历史；最新source/MSRV归档进行中，远程GSS musl/ARM真实运行仍T，非全绿或已发布 |

librdkafka未暴露C接口不构成永久不可实现：本项目已通过Rust公开协议补齐多项。
服务端endpoint/API限制必须与客户端缺口分开。任意Java类加载、JVM内部sensors为永久差异；
完整Connect/Broker启动器与run-class仍有范围边界；JMX、Trogdor REST、metadata-shell及Connect辅助工具已有有限原生入口，见§3。
运行功能由Rust二进制完成，Java/Python仅用于测试oracle和开发资产生成。

## 1. 结论摘要

本项目当前是一个可用的 Rust Kafka 管理与数据 CLI，但还不能称为 Apache Kafka 全部 Bash 工具的完整复刻。

- Apache Kafka 对比基准：`trunk`（本机浅克隆 `/root/code/kafka` 当前为 `89ccd6a`；报告历史段落中的旧提交哈希仍可能指向当时审计点）。
- `a57cc57`/source`39c281f`是旧冻结点；新增能力按顶部与独立证据索引引用，不以入口名称或历史归档推断最新树验收。
- 源码`compatibility_command`实际识别 **39** 个兼容名称；以既有44脚本基线计为 **39/44（88.6%）**。这只表示名称识别，不表示选项或行为完成率；下方详细旧33入口矩阵与新增六项独立证据分列。
- 已验证、实现未验证、可实现缺口、服务端限制和JVM-only差异分别记录；旧17/16评级和75%不能当当前完成率，五个尚无兼容入口的脚本见§3.2。
- 已覆盖的核心领域包括 Topic、Consumer/Share/Streams Group、配置、ACL、分区迁移、console/verifiable/perf 工具、replica verification、dump-log、KRaft storage format/info，以及 cluster/transactions/quorum 等管理路径。
- **尚无兼容入口**：Connect distributed/standalone/mirror-maker、`kafka-server-start`及`kafka-run-class`；已有辅助工具不等价嵌入完整JVM服务或任意Java类（见§3.2）。
- 当前网络栈以 `rdkafka`（librdkafka）为主；`krafka` 仍用于部分 Admin/Fetch/Share 协议路径。

## 2. 状态定义

| 状态 | 含义 |
|---|---|
| V / V历史 | 指定真实场景已验证 / 历史弱证据，按独立审计的范围使用 |
| T / G | 已有执行路径但该场景未验证 / 可原生实现的确定缺口 |
| S / J | 服务端版本/endpoint限制 / JVM-only插件或内部状态差异 |
| 有意差异 | 本项目为了安全或机器可读输出而采用不同默认行为 |

### 2.1 审计方法与统计口径

本报告不是根据 README 或命令名称推断能力，而是同时核对以下证据：

1. Apache Kafka 基准提交的 `bin/*.sh`，以及脚本实际转发到的 Java `*CommandOptions`/`OptionSpec` 定义。
2. 本项目 `src/cli.rs` 的 clap 命令树、`src/commands.rs` 的执行路径、`src/ffi.rs` 的 librdkafka 调用。
3. `tests/cli.rs`、Kafka 3.6.2/4.3.1 集成测试（含 `kafka_full_integration` 完整 testcontainers 矩阵）与固定提交的本地验收资产。新增GitHub Actions仅核对配置，不声称本轮运行结果。

“入口覆盖”只统计可识别的脚本名称；“动作覆盖”统计 list/create/alter 等一级动作；“选项覆盖”必须同时具备解析和有效执行语义。仅能解析、没有后端效果的参数不算支持。本报告不以输出逐字符一致为目标，表格/JSON 属于本项目自己的输出契约。

### 2.2 覆盖度仪表盘

当前仪表盘仅列可从本次代码和证据核验的事实。新增测试wrapper/CI步骤存在，
不等于已执行；以下普通回归来自父工作区实际运行，旧测试总数与覆盖率不再作为当前指标。

| 维度 | 当前状态 | 解读 |
|---|---|---|
| Kafka脚本入口 | 39 / 44（88.6%） | 源码匹配项只读计数，非动作、参数或语义完成率 |
| 动作证据 | 历史33入口分级加六项独立证据 | 见独立审计V/T/G/S/J，避免单一“已支持”掩盖同入口未验收动作 |
| C Admin调用清单 | §12接口库存 | 调用存在不等于所有参数、版本、故障已实测 |
| 本地检查点 | 父default650 passed / 76 ignored，Windows另1 pass；Rust1.96 all-targets严格Clippy/fmt过 | 非最终文档树全矩阵，ignored不计通过，不相加推算覆盖率 |
| 真实broker证据 | 3.6.2 / 4.3.1及4.4 topology指定场景，含多broker/controller | 不外推为所有Kafka release或鉴权/版本笛卡尔积通过 |
| 静态交付 | glibc、双musl/ARM相关配置与既有证据 | 最新source/MSRV归档收口中；远程CI/musl/ARM真实运行待授权推送，不在本地构建musl |

原版动作数 75 的构成：Topics 5、Consumer Groups 6、Share Groups 5、Streams Groups 5、Transactions 6、Features 6、Client Metrics 4、Delegation Tokens 4、Metadata Quorum 3、Configs 2、ACLs 3、Reassignment 5、Cluster 3，其余 18 个入口各 1。Console producer/consumer/share-consumer、E2E Latency、Producer Performance、普通/Share Consumer Performance、Verifiable Producer/Consumer/Share Consumer、Replica Verification、通用 Groups list 与 Streams Application Reset 属于单动作命令；本项目额外把 API versions 也放入 cluster 子命令。

## 3. 顶层脚本覆盖

前述原版75动作统计仅对应旧33入口口径，不是新增六项后的动作总数，不由名称数量推算完成率。

### 3.1 已提供兼容入口的原版脚本

| Apache Kafka 脚本 | Rust 入口 | 状态 | 说明 |
|---|---|---|---|
| `kafka-topics.sh` | `kafka topics` | V / S | list/describe/create/alter/delete；显式partition limit走Rust API75完整分页，默认librdkafka，旧版本明确拒绝 |
| `kafka-console-producer.sh` | `kafka produce` | V历史 / J | 行输入、sync/async、key、JSON、headers、partition、reader config 及主要 producer 调优参数；未复刻可插拔 reader class |
| `kafka-producer-perf-test.sh` | `kafka producer-perf-test` | V / T / J | 三种 payload、限速、key 分布、warmup、事务、延迟分位数及 metrics；完整 Java metrics 和 Java regex 全方言仍有边界 |
| `kafka-e2e-latency.sh` | `kafka e2e-latency` | V历史 | 同步生产/消费、自动建 topic、key/value/header 校验、平均与分位延迟、named/legacy 参数；错误堆栈与个别 optional arg 为有意差异 |
| `kafka-verifiable-producer.sh` | `kafka verifiable-producer` | V历史 | JSON Lines systest 事件、异步 delivery、限速、acks、重复 key、value prefix、create time 与配置优先级；异常类名非 Java FQCN 为有意差异 |
| `kafka-console-consumer.sh` | `kafka consume` | V / J | topic/include/group/partition/offset/from-beginning/max-messages/timeout/isolation、formatter config 和 StringDeserializer；未复刻任意 Java formatter/deserializer class 加载 |
| `kafka-console-share-consumer.sh` | `kafka share-consume` | V / S / J | KIP-932 ShareFetch/ShareAcknowledge、accept/release/reject、超时、formatter、delivery count 与配置优先级；未复刻任意 Java formatter/deserializer class 和全部 Java consumer property |
| `kafka-share-consumer-perf-test.sh` | `kafka share-consumer-perf-test` | V / G / J | 多consumer、吞吐/CSV/native metrics；fetch/socket已真实请求及setsockopt验收，完整Java sensors/任意locale/全历法不等价 |
| `kafka-consumer-perf-test.sh` | `kafka consumer-perf-test` | V / G / J | topic/include、记录/字节吞吐、rebalance/fetch 时间、周期/汇总十列 CSV 和 native metrics；Java metrics 集合、完整日期格式与 rebalance 回调精度不完全等价 |
| `kafka-verifiable-share-consumer.sh` | `kafka verifiable-share-consumer` | V / T | JSON事件、sync/async/auto；真async有界回调/drain、多broker逐partition部分结果已实测 |
| `kafka-verifiable-consumer.sh` | `kafka verifiable-consumer` | V历史 / T / J | JSON Lines systest 事件、assignment/revocation、records/commits、classic 与 KIP-848 protocol、static membership 与 reset policy |
| `kafka-replica-verification.sh` | `kafka replica-verification` | V / G | 按 broker 拉取 replica 数据、batch offset/CRC 校验、max lag 周期报告；原版多线程 barrier 改为异步并发 Fetch |
| `kafka-dump-log.sh` | `kafka dump-log` | V / T / J | 五类专用decoder含Share矩阵、四类内置key/value decoder、magic0/1压缩/损坏官方corpus；有限版本/字节组合 |
| `kafka-storage.sh` | `kafka storage` | V / S | 真二进制checkpoint、feature/voter/SCRAM引导、官方reader和真实启动、quorum加入、原生mapping/deps；有限release范围 |
| `kafka-consumer-groups.sh` | `kafka groups` | V历史 / V / G | list/describe/delete/reset/delete-offsets；逐分区错误保留、原版允许exit0；regex/epoch/完整故障组合有边界 |
| `kafka-groups.sh` | `kafka all-groups` | V | 真实Classic/Consumer/Share/Streams同时活跃，13组type/protocol/shortcut原版精确集合差分 |
| `kafka-share-groups.sh` | `kafka share-groups` | V历史 / T | 五动作实现；4.3四策略/offset删除/重放，4.4六组追加目标/双向CSV/Classic commit初始化Share已实测；有限版本/权限 |
| `kafka-streams-groups.sh` | `kafka streams-groups` | V / T / S | 真实Streams恢复/管理；4.4 API89 v1完整11节点图对Java/DSL，4.3明确Unsupported；插件持久性有限 |
| `kafka-streams-application-reset.sh` | `kafka streams-application-reset` | V / T | 15组真实策略、完整CSV scope拒绝、真实stale force四组合；force dry-run也驱逐；allowlist提前拒绝是安全差异 |
| `kafka-configs.sh` | `kafka configs` | V / S | 普通/default/logger/quota/SCRAM资源及纯controller真实路径；按endpoint区分可写与不可查询API |
| `kafka-client-metrics.sh` | `kafka client-metrics` | V历史 | list、describe、alter、delete、自动生成 Kafka UUID 名称及全部 subscription 配置参数 |
| `kafka-features.sh` | `kafka features` | V / S | 六动作；独立双版本oracle与有限真实upgrade/safe或unsafe downgrade/disable读回见审计E31，不外推任意metadata可逆或future映射 |
| `kafka-transactions.sh` | `kafka transactions` | V / T | 六动作；真实open事务abort、存活producer fencing、coordinator丢失orphan恢复及故障拒绝 |
| `kafka-metadata-quorum.sh` | `kafka metadata-quorum` | V / S | describe status/replication、真实多controller add/remove、observer加入/catchup/重启/多数派写入 |
| `kafka-delegation-tokens.sh` | `kafka delegation-tokens` | V / S | 四动作真实issuer生命周期、token SCRAM登录/mTLS/controller；token身份管理请求服务端拒绝 |
| `kafka-get-offsets.sh` | `kafka offsets` | V历史 / T / S | 普通及分层spec执行路径；4.3实际offload/驱逐/远端读，六spec与GetOffsetShell差分；非所有云存储/版本 |
| `kafka-acls.sh` | `kafka acls` | V / S | C Admin与Rust协议fallback；USER/token/新操作、broker/controller和旧版授权；shortcut+deny按原版拒绝 |
| `kafka-reassign-partitions.sh` | `kafka reassign` | V / S | generate/execute/verify/cancel/list、真实跨broker/logdir迁移/重启与throttle；controller需broker输入完成依赖数据的动作 |
| `kafka-delete-records.sh` | `kafka delete-records` | V | JSON、非负及-1 highwater实际删除；预览/兼容立即执行与逐partition错误exit0差分 |
| `kafka-leader-election.sh` | `kafka leader-election` | V / T / S | preferred实际变化；unclean真实RF2 stale replica/失ISR后选主及LEO2→1读回，指定故障序；兼容脚本立即执行 |
| `kafka-log-dirs.sh` | `kafka log-dirs` | V | broker/topic过滤；真实空/非空/失败目录保留，顶层/传输错误非零；目录行内错误可exit0 |
| `kafka-broker-api-versions.sh` | `kafka api-versions` | V | 全 broker 或指定 broker 的 API version 范围 |
| `kafka-cluster.sh` | `kafka cluster` | V / S | broker/controller真实ID、fenced endpoints及unregister；旧controller版本能力不足明确拒绝 |
| `kafka-metadata-shell.sh` | `kafka metadata-shell` | 有限原生实现 | [shell证据](../tests/fixtures/METADATA_SHELL.md)，不加载任意Java类 |
| `kafka-jmx.sh` | `kafka jmx` | 指定实测 | [RMI/TLS查询](../tests/fixtures/JMX_NATIVE.md)，非任意Java对象执行 |
| `kafka-server-stop.sh` | `kafka server-stop` | 指定实测 | [OS进程操作](../tests/fixtures/SERVER_STOP_NATIVE.md)，不启动broker |
| `trogdor.sh` | `kafka trogdor` | 有限REST client | [Trogdor](../tests/fixtures/TROGDOR_NATIVE.md)，agent/coordinator服务仍为外部Java进程 |
| `connect-internal-topics.sh` | `kafka connect-internal-topics` | 有限原生实现 | [内部topic工具](../tests/fixtures/CONNECT_INTERNAL_TOPICS.md)，不运行Connect worker |
| `connect-plugin-path.sh` | `kafka connect-plugin-path` | 有限原生实现 | [插件路径](../tests/fixtures/CONNECT_PLUGIN_PATH.md)，不加载任意Java插件类 |

兼容入口可以通过软链接名称调用，支持带或不带 `.sh` 后缀。对原版使用 `--create`、`--describe` 等动作 flag 的部分脚本，会自动改写为 Rust 子命令。原版 mutation 动作会同时保留“立即执行”语义，不会被静默降级为预览；`kafka-cluster.sh` 接受原版 `cluster-id` 名称及 `-b/-c/-i` 短参数，同时保留 `id` 作为原生别名。

### 3.2 有意不实现 / 无法等价复刻的原版脚本

当前 **5** 个原版脚本尚无兼容入口；不把完整JVM服务等同于已经提供的原生辅助工具。

| 类别 | 脚本 | 不实现原因 |
|---|---|---|
| Kafka Connect 运行时 | `connect-distributed.sh`、`connect-standalone.sh`、`connect-mirror-maker.sh` | 启动完整 Connect/MirrorMaker 工作进程，不是客户端管理工具 |
| Broker 进程 | `kafka-server-start.sh` | 启动完整Kafka broker/JVM，已有server-stop不代表原生broker运行时 |
| JVM 基础设施 | `kafka-run-class.sh` | 通用 Java classpath runner |

**已有入口的边界**：storage与dump-log已包含真实磁盘格式/专用decoder实现，
不再是残差JSON或占位入口；有限release/schema版本仍须保留。replica故障已由真实RF2
数据与代理验收，尚未穷尽所有版本/压缩/并发组合。Java插件、内部sensors等见§5。

## 4. 已覆盖命令的详细对比

### 4.1 Topics

list、describe、create、alter、delete保留原生及兼容脚本入口；支持手工assignment、
默认partition/RF sentinel、if-exists、topic UUID、internal/ISR/leader/override过滤。
常用生产消费、多broker副本/ISR/掉队恢复有真实证据，全Java regex方言不承诺。

显式 `--partition-size-limit-per-response` 经 `8826325` 改为Rust公开API75 v0：
每页实际发送limit并遍历cursor至结束，排序合并完整结果；默认无显式limit仍走librdkafka。
统一认证与总timeout覆盖discovery/metadata/pages/configs，不按页重置。
真实4.3.1所选3+4个partition在limit1/2下分别7/4个请求，Java limit1也为7；
完整字段与默认输出一致，alias/空PATH及过滤实际验证。真实3.6.2默认describe成功，
显式limit明确Unsupported且不发API75；未来未知版本同样明确拒绝。
重复/空非终cursor、截断、超大数组、授权错误与慢页总预算均有真实帧代理验收，
错误无panic/无部分JSON。见 [分页证据](../tests/fixtures/TOPIC_PARTITION_LIMIT.md)。

表格/JSON为本项目输出契约；原版废弃且无效果的topics delete-config由configs实际修改替代。

### 4.2 Console Producer

已支持：topic、acks（含原版 `--request-required-acks` 名称）、compression（含可省略值并默认 gzip 的 `--compression-codec`）、stdin 行输入、JSON 输入、指定 partition、headers、`--sync` 逐条等待和默认异步排队、`--command-property` 及旧名 `--producer-property`，兼容脚本也接受废弃的 `--producer.config`。默认 `LineMessageReader` 的 `--reader-config` Java properties 文件、规范 `--reader-property` 及旧名 `--property` 已支持 parse.key、key.separator、parse.headers、headers.delimiter、headers.separator、headers.key.separator、ignore.error、null.marker，并保留 header 顺序和重复 key；命令行 property 覆盖文件值。原版 batch-size、覆盖它的废弃 max-partition-memory-bytes、message-send-max-retries、retry-backoff-ms、timeout/linger、request-timeout-ms、metadata-expiry-ms、max-block-ms、max-memory-bytes、socket-buffer-size 均已实现；metadata-expiry-ms 精确映射 `metadata.max.age.ms`，max-block-ms 控制本地队列满时的等待上限。

Producer 配置遵循原版三层优先级：显式 CLI 选项覆盖 `--command-property`/配置文件，property 覆盖脚本默认值。未配置时对齐原版的 acks `-1`、batch size `16384`、retries `3`、retry backoff `100ms`、linger `1000ms`、request timeout `1500ms`、metadata max age `300000ms`、max block `60000ms`、buffer memory `32MiB`、socket send buffer `102400` 和 client id `console-producer`。Java producer property `buffer.memory`、`send.buffer.bytes`、`max.block.ms` 会分别转换为 librdkafka 队列容量、socket buffer 和本地排队等待语义，不会作为无效 librdkafka 配置透传。

原版 `--line-reader org.apache.kafka.tools.LineMessageReader` 可显式传入；其他 Java 自定义 line reader class 会明确返回 unsupported，因为原生二进制不能加载 JVM 插件。其他底层 producer 配置仍可通过 `--command-property key=value` 传入。

### 4.3 Console Consumer

已支持：topic 或整串 `--include` 正则、group、partition、offset、from-beginning、max-messages、`--timeout-ms` 空闲退出、read_committed/read_uncommitted isolation level、skip-message-on-error、JSON、print-key、key separator、`--command-property` 及旧名 `--consumer-property`，兼容脚本也接受废弃的 `--consumer.config`。默认 `DefaultMessageFormatter` 的 `--formatter-config` Java properties 文件、规范 `--formatter-property` 及旧名 `--property` 支持 print.timestamp、print.partition、print.offset、print.delivery、print.epoch、print.headers、print.key、print.value、key.separator、line.separator、headers.separator、null.literal；命令行 property 覆盖文件值，并直接写出消息原始 bytes。include 使用 librdkafka 的动态 POSIX ERE 订阅，并直接由 librdkafka 编译校验，不再先用不同方言的 Rust regex 错误拒绝；它仍不等价于全部 Java Pattern 扩展。未显式指定 group 时会生成 `console-consumer-*` 临时 group，并在用户没有配置 `enable.auto.commit` 时默认关闭自动提交；显式 group、配置文件 `group.id` 与命令行 property 的值必须一致。手工 partition 与 group 互斥；`--offset` 必须配合 partition，接受 `earliest`、`latest` 或非负整数，未指定时与原版一致使用 latest。`--from-beginning` 与显式 offset 互斥，并拒绝冲突的 `auto.offset.reset`；CLI isolation level 覆盖 properties，未提供 CLI 值时保留 property 或使用 read_uncommitted 默认值。

与原版一致，`--max-messages 0` 在 poll 前立即结束，`-1` 表示无限消费；负 `--timeout-ms` 表示不启用空闲超时，未指定该选项时也不会被全局管理请求的 30 秒默认值污染。producer/consumer 的废弃 property 名称仍可单独使用，但与对应的新名称同时出现时会像原版一样报错；废弃 config 文件名与 `--command-config` 也互斥。

原版 `--formatter org.apache.kafka.tools.consumer.DefaultMessageFormatter` 可显式传入。`--key-deserializer`、`--value-deserializer` 以及 formatter property 中的 key/value/headers deserializer 已支持 Kafka `StringDeserializer`，包括 formatter property 覆盖 CLI class、UTF-8/UTF8 encoding 校验和非法 UTF-8 替换字符语义。其他自定义 Java formatter/deserializer class 和 systest events 不支持，并会明确返回 unsupported，而不是静默忽略。`print.epoch` 通过 librdkafka `rd_kafka_message_leader_epoch` 输出真实 leader epoch，未知时按原版输出 `NOT_PRESENT`；普通 consumer 没有 delivery count 时 `print.delivery` 仍输出 `NOT_PRESENT`。其他底层 consumer 配置可通过 `--command-property` 传入。

### 4.4 Consumer Groups

已支持：

- list 使用 librdkafka `ListConsumerGroups` Admin API，支持裸 `--state`/`--type` 展示列，以及逗号分隔的 broker-side state/type 过滤。
- describe 默认 offsets 视图以及 `--state`、`--members`、`--offsets`；支持重复 `--group` 和 `--all-groups`，state/members 使用 librdkafka `DescribeConsumerGroups` Admin API。
- committed offset、log end offset、lag 和错误列。
- members 输出已解码的当前和 target topic-partition assignment；state 输出 group type、assignor、member count 与 coordinator。
- describe 支持原版 `--verbose`：offset 视图增加 librdkafka 返回的 committed leader epoch；members 视图增加 current/target epoch 与 assignment，并在同组同时存在 classic/consumer protocol 成员时按原版增加 `UPGRADED`；state 视图增加 group epoch 与 target assignment epoch；非 verbose members 只显示 partition 数量。描述主体继续来自 librdkafka，Kafka 4 consumer protocol epoch/member type 由 ConsumerGroupDescribe 协议结果按 group/member ID 合并；unknown 不会误报为未升级。
- delete group 支持重复 `--group` 和 `--all-groups`；delete-offsets 支持重复裸 topic 与 `topic:partition,partition`，单个 librdkafka 请求可携带跨 topic partition list；原生子命令默认预览并通过 `--execute` 执行，兼容脚本的原版 `--delete`/`--delete-offsets` 动作立即执行。
- reset offsets：支持重复 `--group`/`--topic`、`--all-groups`、`--all-topics`、原版 `topic:partition,partition` selector、`--dry-run`/`--execute`，以及 earliest、latest、absolute offset、shift-by、current、datetime、ISO-8601 duration；支持原版 `--export` 与 `--from-file` 无表头 CSV（单 group 三列、多 group 四列），导入校验选择范围、重复目标并按 log start/end 边界调整 offset；执行阶段使用 librdkafka `AlterConsumerGroupOffsets` Admin API。
- `validate-regex` 可在不提供 bootstrap-server 时独立校验正则；兼容脚本入口的原版 `--validate-regex` 会自动改写到该子命令，结果使用表格/JSON 输出。语法由 Rust regex/librdkafka 可用集合约束，不宣称覆盖所有 Java Pattern 扩展。
- 接受原版 `--timeout`，并覆盖该 Consumer Group 命令的 Admin 请求和 group 稳定等待超时；原生全局 `--timeout-ms` 继续作为其他命令族的通用扩展名。

缺少或有差异：

- librdkafka 2.12 未暴露 Kafka consumer protocol epoch；项目只在 verbose state/members 请求时增加协议描述并合并这些列，因此该路径仍受独立协议客户端鉴权边界约束。
- Kafka 4.4 的 `kafka-consumer-groups.sh --state` 新增 `Assigning`、`Reconciling`；librdkafka 2.12 的公开 consumer-group state 枚举只能表达旧的五种状态，因此这两个过滤值使用 ListGroups v5 加 ConsumerGroupDescribe 协议路径读取原始状态字符串。其余状态仍使用 librdkafka broker-side filter。`NotReady` 与 `Share`/`Streams` 属于 Kafka 的其他 group 模型，原版 consumer-groups 入口本身也不接受它们，因此不计为该入口缺口。
- `validate-regex` 的 Kafka 4.4 帮助文案要求 RE2 格式，但原版实现实际调用 Java `Pattern.compile`；本项目使用 Rust `regex`，与 RE2 安全集合接近但并非 Java Pattern 的逐语法等价实现。

### 4.5 Configs

支持topic/broker/default/group/logger/client-metrics配置、user/client/IP复合quota、
双SCRAM凭据、selector、分组config解析、add-config-file及预览/execute。
broker default空资源名由Rust协议路径表达，不能据C setter限制声称无法实现。
纯controller DescribeCluster引导、安全/切换、默认配置写读回与SCRAM真实登录已验收，
见 [controller证据](../tests/fixtures/kafka-controller/VALIDATION.zh-CN.md)。

按实际endpoint能力区分：4.3.1 controller的API49 quota写、API51 SCRAM写有实际证据；
API48未公布，API50虽公布但查询实际拒绝，查询改用broker端点。
broker logger等broker依赖操作需对应broker连接；不是所有API都能由controller完成。
认证组合有限，不宣称每资源×动作×机制全部覆盖；敏感password不在预览回显。

### 4.6 Get Offsets

普通OffsetSpec走librdkafka，tiered -4/-5/-6用公开ListOffsets v11 fallback。
`7232b93`不再只有协议证据：真实4.3.1 broker生产160条，上传范围[0,62]/[63,125]，
确认首个本地段被驱逐，再由Rust消费record0证明实际remote read。
earliest=0/latest=160/earliest-local=126/latest-tiered=125/
earliest-pending-upload=126/max-timestamp=159与官方GetOffsetShell六查询一致。
这些数值是该次实际分段观察，不是固定batching契约。
见 [tiered证据](../tests/fixtures/TIERED_OFFSETS.md)。

使用broker侧测试filesystem RemoteStorageManager和真实TopicBasedRemoteLogMetadataManager，
插件及Java/Python不进入Rust运行时。单broker/fs插件验收不推广为云插件鉴权、
远端故障、多broker tiered迁移或全部版本兼容。

### 4.7 ACLs

list/add/remove包含librdkafka常用路径及Rust公开协议fallback，补USER、
DelegationToken、TwoPhaseCommit/CreateTokens/DescribeTokens等枚举；
新资源受实际协商版本限制，不再以C枚举缺失拒绝全部能力。
真实4.3.1 broker/controller及3.6.2旧版本有CRUD/授权、prefix/host/deny证据，
合法空列表与未授权假空分开验证；未知枚举/未来版本明确失败。
见 [native ACL](../tests/fixtures/ACL_NATIVE_AUDIT.md)、
[legacy ACL](../tests/fixtures/ACL_LEGACY_AUDIT.md)。

producer/consumer快捷角色与deny组合原版即禁止，本项目同样拒绝，不列缺陷。
TwoPhaseCommit ACL创建不证明2PC事务执行；混合响应单元测试不自动成为真broker证据。
remove预览/force及结构化输出有意不同于逐字Java文本。

### 4.8 Partition Reassignment

generate/execute/verify/cancel/list及rate/logdir throttle生命周期已有真实多broker证据，
包含跨broker数据迁移、物理目标目录、future/部分目录结果、重启后完成、
ongoing取消回原assignment和离线broker清理哨兵。完成后才清理限流，
preserve与cleanup分别验收，不以同副本no-op代替迁移。

controller路径的generate/RF/verify/throttle/logdir所需broker数据，通过显式broker输入提供，
独立凭据和clusterID一致性校验已实测；不能从controller endpoint伪造broker topology。
见 [broker input与部分目录](../tests/fixtures/CONTROLLER_BROKER_INPUT.md)。

### 4.9 Delete Records

支持JSON计划、原生预览/execute、兼容脚本原版立即执行；`58ae9f5`补官方
offset=-1 high-watermark sentinel，小于-1拒绝。
真实4.3.1生产后native/Java删除，earliest/latest由[0,3]变[3,3]，独立Java读回；
预览不改变状态，混合partition错误对照原版可exit0且必须看行内error。
见 [sentinel证据](../tests/fixtures/DELETE_RECORDS_SENTINEL.md)。

### 4.10 Leader Election

preferred/unclean、单partition/JSON/全部选择与原生预览/兼容立即执行均有实现。
preferred实际leader变动有旧多broker证据；
`0ed4ba5`产品修复及`17acef6`fixture补真实4.3.1 RF2数据边界：
两副本确认首条，停broker2后leader1再确认第二条，读LEO=2；
停broker1、仅恢复stale broker2，确认leader=-1后显式unclean，
读回leader2/ISR[2]/LEO=1。full与exact均通过，专属容器/网络/三端口已清理。

修复真实FFI残差：non-null error对象若code=NO_ERROR应成功，不能误报"Success"失败；
真实错误与ElectionNotNeeded仍分别处理。
见 [unclean证据](../tests/fixtures/UNCLEAN_ELECTION.md)；
明确这是数据丢失演示的隔离fixture，非所有故障顺序/授权/版本全矩阵。

### 4.11 Log Dirs

broker/topic过滤返回目录/容量/副本信息。`d2db311`保留真实空目录与失败目录，
不再仅展平partition而丢失目录层；目录行可使用null partition字段。
真实双目录先全空再写入确认消息，原版差分覆盖API35 v1–v4；
目录KafkaStorageException保留且与原版exit0一致，顶层错误、截断、断连非零，
不输出误导空成功。见 [log dirs验收](../tests/fixtures/LOG_DIRS_ACCEPTANCE.md)。
controller迁移的future/部分目录与重启证据另见§4.8。

### 4.12 Broker API Versions

真实broker API范围与鉴权查询已有证据。`a89a16e`规定原生扩展
`--broker`显式选择不存在ID时明确拒绝，不再空成功。
同一真实多broker脚本验证broker1实际API和missing999拒绝，见
[broker选择证据](../tests/fixtures/UNCLEAN_ELECTION.md)。
该扩展契约与原版入口能力分开，不宣称所有future-only范围/端点选择已验收。

### 4.13 Cluster

broker默认ID/endpoints仍走librdkafka DescribeCluster；fenced包含使用协议v2，
原生api-versions扩展与兼容cluster-id/id及短参数保留。
纯controller独立会话已真实验证ID、endpoints、unregister、fenced注册集合变化及故障切换，
不再是依赖Metadata初始化的未验证占位。
3.6.2旧controller缺DescribeCluster v1时明确Unsupported；不能从broker成功外推controller。
见审计E3/E4。

### 4.14 Client Metrics

已支持原版全部四个动作：list、describe、alter 和 delete。describe 可指定 `--name` 或枚举全部 subscription；alter 要求 `--name` 与 `--generate-name` 二选一，生成名称使用与 Kafka `Uuid.randomUuid()` 相同的 version 4 UUID、URL-safe Base64 无 padding、排除连字符表示规则。`--interval`、可重复 `--match` 和可重复 `--metrics` 均已实现；显式空值会按原版生成 DELETE 配置操作，非空 interval 按 Java `Integer.parseInt` 的 32 位整数边界校验。delete 先读取资源的现有动态配置，再逐项删除。

Client Metrics 使用 Kafka ListConfigResources API 74、DescribeConfigs API 32 和 IncrementalAlterConfigs API 44，并把写请求路由到 controller。原生 `kafka client-metrics alter/delete` 默认预览并要求 `--execute`；`kafka-client-metrics.sh --alter/--delete` 兼容入口按原版立即执行。结果通过 `comfy-table` 或 JSON envelope 输出，因此排版不是原版逐字符复制。

### 4.15 Features

describe/指定node、upgrade/downgrade/disable及本地version-mapping/feature-dependencies
均原生实现。[独立Features验收](../tests/fixtures/FEATURES_CATALOG_AUDIT.md)提供78项双版本
FeatureCommand差分、8负例及12项真实更新/拒绝后Java finalized读回：safe/unsafe
streams.version 1→0、升级/恢复1、disable0，metadata30→29服务端拒绝且全级别不变。
不承诺所有feature或metadata普遍可逆。

`16953f0`共享已验证4.3纯默认/依赖，保留实际4.4生产31..33/share2窄overlay；
34仅显式实验查询，默认固定4.3-IV0，不与4.4工具默认33混同。
storage format默认/生产guard未改变；storage专用差分见§4.33，不移作未来版本全量证明。

### 4.16 Transactions

list、describe、describe-producers、find-hanging、abort、forceTerminateTransaction均原生实现。
`35d2a0b`/`0835a96`补真实4.3.1恢复验收：open事务与前后消息、
正确start-offset marker推进LSO/read_committed并隐藏aborted payload，
非法offset不清open状态；对存活Rust producer真实fencing、非零退出和终态/epoch读回；
仅隔离测试broker coordinator日志丢失后，Rust/Java检出相同orphan并abort恢复。
这不是空list或missing-ID测试。

API65/66断连必须非零且不假报hanging；无open candidate无需coordinator RPC仍可空成功。
真实TransactionalIdNotFound race保留原版no-owner语义。
见 [恢复证据](../tests/fixtures/TRANSACTIONS_RECOVERY.md)；
单隔离broker故障不外推所有多broker/版本/鉴权组合。

### 4.17 Metadata Quorum

describe status/replication、DescribeQuorum v2、Add/RemoveRaftVoter API80/81已有原生路径，
broker发现controller和纯controller独立会话均有真实证据。
四voter→三voter、observer加入/catchup、storage新节点格式化后observer→voter、
重启及依赖新voter的多数派实际metadata写入均已验收，不再只dry-run/codec。
见审计E3/E9及 [quorum fixture](../tests/fixtures/verify_storage_quorum.py)。

端点版本、授权、动态quorum配置和多数派约束仍是服务端条件；
旧controller拒绝不能误报为完整兼容。

### 4.18 Delegation Tokens

create/describe/renew/expire、owner/requester/renewer、v3 owner协商、标准Base64 HMAC、
period=-1及时间字段均有执行路径。真实issuer生命周期、token SCRAM登录、
过期后新连接拒绝、mTLS组合和独立controller token认证见
[token证据](../tests/fixtures/kafka-token/README.md)、
[token+mTLS](../tests/fixtures/kafka-token/TOKEN_MTLS.md)、
[controller token](../tests/fixtures/kafka-token/CONTROLLER_TOKEN.md)。

token-authenticated session管理请求被实际服务端拒绝；PLAINTEXT安全拒绝不是唯一验收，
也不将被拒绝的管理操作标成实现缺失。不承诺expire立即断开已存在连接或所有auth/API组合。

### 4.19 Groups

已支持原版唯一动作 `--list`，兼容入口 `kafka-groups.sh --list` 会改写为原生 `kafka all-groups list`。无过滤时通过 ListGroups v5 枚举所有 broker 上的 Classic、Consumer、Share 和 Streams group，输出 GROUP、TYPE、PROTOCOL 三列；`--group-type` 接受原版四种类型且可与精确 `--protocol` 组合。`--consumer` 按原版同时匹配 Consumer type，以及 protocol 为 `consumer` 或空字符串的 Classic/simple group；`--share` 和 `--streams` 按 group type 匹配。三个快捷过滤器与 type/protocol 过滤器按原版互斥。

该入口不能复用 librdkafka 2.12 的 `ListConsumerGroups` 结果，因为公开 C API 的 group type 枚举只有 Classic 和 Consumer；实现使用现有 Kafka 协议客户端保留 v5 返回的未知新类型字符串，从而不会丢弃 Share/Streams。表格由 `comfy-table` 渲染，JSON 使用统一 envelope，因此仅内容语义对齐，不逐字符复制 Java 的列宽。

真实all-groups补充：`a6f51f3`同时运行Classic/Consumer/Share成员与Stable Streams应用，
本入口13组无过滤、shortcut、四type、实际protocol、unknown及组合不匹配查询，
与原版GroupsCommand精确group集合一致；不是借streams-groups成功推断本入口。
见 [活跃all-groups证据](../tests/fixtures/STREAMS_RECOVERY.md)。

### 4.20 Share Groups

已支持原版全部五个动作：list、describe、delete、reset-offsets 和 delete-offsets。兼容入口 `kafka-share-groups.sh` 会将 `--list/--describe/--delete/--reset-offsets/--delete-offsets` 改写为原生子命令；原版 mutation 保持立即执行，原生入口继续提供预览与 `--execute` 安全边界。

- list 支持 `--state` 过滤和状态列，只返回 Share 类型 group。
- describe 支持重复 `--group` 或 `--all-groups`，以及原版 members/state/offsets 三种视图；成员视图包含 consumer ID、host、client ID、member epoch 和按 topic/partition 排序的 assignment，offsets 视图包含 start offset、leader epoch、Kafka 4.4 可用时的 lag 与逐 partition error。
- delete 支持重复 group 与 all-groups，并在执行前验证目标确为 Share Group 且已进入 Empty 状态。
- reset-offsets 支持单 group、重复 `--topic`/`--all-topics`、earliest/latest/absolute/current/datetime、无表头 CSV `--from-file`、dry-run/execute 和 CSV export；会结合 topic metadata、watermark、timestamp 与当前 share offset 生成计划。
- delete-offsets 支持单 group 与重复 topic，并返回逐 topic 结构化 mutation 结果。

Share Group Admin API 尚未由 librdkafka 2.12 的公开 C API 暴露，因此 list 复用 ListGroups，状态/成员使用 ShareGroupDescribe API 77，offset 描述、修改与删除分别使用 API 90、91、92。API 90–92 从 v0 起使用 flexible protocol；`krafka 0.14` 对未知新 key 默认旧 header，实现显式补齐 request/response tagged fields，并由 Kafka 4.3.1 真机测试验证，不依赖仅解析参数的假实现。所有非流式结果均经过统一 `comfy-table`/JSON 输出层。

Kafka 4.3.1 集成测试会创建真实 ShareConsumer 和 Share Group，验证 list、state/members/offsets describe，成员退出后的 Empty 状态，以及 reset、delete-offsets、delete 的执行闭环。Kafka 3.6.2 回归验证旧 broker 上空 Share Group 列表路径；Console Share Consumer 作为独立入口另有数据面闭环测试。

4.3.1真实闭环由`937af00`补齐：earliest/latest/datetime/all-topics四策略从相同seed做
native/Java dry-run与execute，精确start-offset读回、active/非法输入零offset/topic副作用，
确认后不重投、earliest重放、latest不重放及inactive offset-delete真实状态移除。
start_offset是in-flight下界，不伪称classic next commit。
原版4.3不接受current/exact/CSV，这些扩展已由`f11ae47`（开发`e42b3e4`）在4.4独立验收：exact/current/CSV含clamp六组追加目标，双向export/import；
真实Classic consumer commit8导出CSV初始化两个absent Share组，preview不创建组、execute读回8且首次只收offset8。
缺offset列时原生严格拒绝、零offset/topic副作用，Java默认0再clamp到earliest=2并commit，是明确安全差异；
不能误称两者均拒绝。见 [4.4 Share证据](../tests/fixtures/SHARE_GROUP_OFFSETS_44.md)。
coordinator/KIP848/授权和更多版本仅保留验证边界，不扩成新队列；
group删除/多topic部分错误仍是独立范围。
见 [Share offsets](../tests/fixtures/SHARE_GROUP_OFFSETS.md)。

### 4.21 Streams Groups

list、describe state/members/offsets、delete、reset-offsets、delete-offsets及内部topic管理
已由 `433b210`/`7f43b18`/`1237c7b` 的真实4.3.1 Streams协议应用验收：
两个subtopology、实际repartition/changelog、Stable/Empty成员和task/commit/lag，
清本地状态后从changelog恢复计数；停止→earliest reset/内部topic删除→重启重放输出，
并读回offset和内部topics消失/重建。active/inactive offset删除保留真实逐partition结果，
与Java exit0语义一致，不再掩盖partition错误。

真实4.3.1只公布API89 v0，完整图请求仍明确Unsupported。`0c7aea0`已用SHA512核验的
官方4.4.0发行包和InMemoryTopologyDescriptionPlugin实际返回API89 v1完整11节点图，
对原版及本地DSL比较SOURCE/PROCESSOR/SINK、topic/store/每条edge等完整结构，
仅排除global-store展示编号，并在确认实际topic后解析逻辑repartition名称。
停app仍可查询、重启续处理count3/commit4且图不变。
见 [4.3恢复](../tests/fixtures/STREAMS_RECOVERY.md)、
[4.4完整图](../tests/fixtures/STREAMS_TOPOLOGY_V1.md)。
该内存插件不证明broker重启/协调器故障转移持久，不承诺无plugin或所有版本完整图。

### 4.22 Streams Application Reset

经典入口已合入产品 `e3e6d40` 与fixture `2d3af7d`。
真实classic consumer建立commit和membership，官方4.3.1 StreamsResetter独立差分：
15组earliest/latest/absolute/clamp/shift/datetime/duration/CSV策略，
逐次dry-run/execute读回全部offset与topic；CSV完整scope（外部topic、非法partition、
intermediate行）在写offset/删topic前拒绝。
真实stale member需先确认三个partition assignment再SIGSTOP；native/Java
dry-run/execute四组合均完成驱逐与相应状态验证。
见 [经典reset证据](../tests/fixtures/CLASSIC_STREAMS_RESET.md)。

保留安全/行为差异：force dry-run也先驱逐成员，只有offset/topic不变；
force非法计划不保证membership不变。internal allowlist无效时Rust提前验证、零offset/topic副作用，
Java先commit再报错且topics未删；不复制其部分副作用。
重复CSV/负offset原生拒绝，而Java分别last-wins/clamp，不宣称这两项相同。
本fixture是classic成员管理策略验收，不借§4.21真实Streams协议应用恢复冒称任意经典拓扑恢复。

### 4.23 Console Share Consumer

已支持 Kafka 4.4 原版的数据面与主要参数：必需 topic、默认 `console-share-consumer` group/client ID、显式 group、max-messages、累计空闲 timeout、formatter/config/property、StringDeserializer、systest shutdown marker，以及默认 ACCEPT、`--release`、`--reject` 和 `--reject-message-on-error`。Share group 强制使用 explicit acknowledgement mode，每批记录在下一次 poll 前通过 ShareAcknowledge 提交；delivery count、leader epoch、headers、key/value 与 timestamp 均进入共享的 native DefaultMessageFormatter，另提供 JSON 流扩展。

该路径使用 `krafka 0.14` 的 KIP-932 ShareHeartbeat、ShareFetch 和 ShareAcknowledge 实现，因为 librdkafka 2.12/rdkafka 尚未提供 Share Consumer 数据面。标准 properties 文件与重复 `--command-property` 遵循“命令行覆盖文件”，group ID 从三处提供时必须一致；当前会映射认证、client/group ID、request/session/heartbeat timeout、max.poll.records、fetch wait、metadata age/idle 和 client rack。其他 Java consumer property 尚不能全部下推，因此评级为部分支持；任意 Java formatter/deserializer 插件同样无法由原生二进制加载并会明确报错。

Kafka 4.3.1 集成测试先为 Share group 配置 `share.auto.offset.reset=earliest`，启动本 CLI 并确认 group 注册，再实时生产消息，实际验证 ShareFetch、delivery count 格式化与 ACCEPT ShareAcknowledge 闭环。该 broker-side group 配置是必要的测试前置：Kafka Share group 默认 reset 策略是 latest，不能通过错误地预置旧消息来验证 consumer。Kafka 3.6.2 不支持 KIP-932 数据面，仅作为其余命令的回归矩阵。

### 4.24 Verifiable Share Consumer

JSON Lines事件、verbose记录/partition summary、offset reset和ack pattern保留。
async已是真有界8批回调：按broker完成结果计数，退出drain、超时/ACL失败和
sync/async/auto多broker两partition成功一失败均有真实数据与帧代理证据，
不是同步commit伪异步。见 [completion](../tests/fixtures/SHARE_COMPLETION_ACL.md)
及 [partial fixture](../scripts/test-share-partial.py)。

每种pattern与所有Share服务端版本/Java consumer property组合未穷尽；任意Java插件不加载。

### 4.25 Share Consumer Performance

支持多consumer/thread、记录/key+value字节吞吐、idle timeout、周期/逐consumer/汇总CSV、
配置优先级、native connection metrics及退出ack/close。
`72bb81e`将fetch-size真实写入ShareFetch MaxBytes、socket-buffer-size传入TCP SO_RCVBUF，
真实4.3.1三组native/Java各消费20条，代理读请求和strace成功setsockopt共同证明生效。
内核可限制/加倍buffer，KIP-74首批可超过fetch上限，不能宣称严格response ceiling。
见 [选项验收](../tests/fixtures/SHARE_PERF_OPTIONS.md)。

日期与consumer perf共用原生formatter：quoting、常见时区/毫秒已有官方差分；
固定Locale.US日期范围已扩展见§4.26，任意locale/全历法仍不等价。native metrics不冒充Java sensors，全部Java properties不保证映射。

### 4.26 Consumer Performance

topic/include、fetch/socket、吞吐/timeout、rebalance/fetch时间、周期/十列CSV与native metrics
已有真实消费证据。日期已合入`d2cda24`（开发`124611f`），固定Locale.US、
Sunday/minimum-one周规则，补Y/w/W/F/G/L，八时区33,280项真实Java差分，
包括year10000、week边界、DST毫秒及既有quoting/负epoch/时区字段。
前1583含BCE/混合历法拒绝；前1900地域时区拒绝，受支持固定UTC/GMT允许。
超出范围显式诊断/date-format-error标记，不伪造全Java历法。
不受host locale影响，不等价任意locale/CLDR名称/整个signed-long时间范围或任意tzdata版本。
见 [日期边界](../tests/fixtures/PERF_DATE_COMPAT.md)。

真实native/Java producer/consumer各200条/6400 payload bytes；
`native-librdkafka.*`来自实际异步callback，短运行缺snapshot报告不可用，不填假零。
`ec01937`导出SDK快照所有实际numeric字段，`native-librdkafka.raw/…`使用RFC6901路径，
保持有符号/无符号/float、单位、缺失语义及排序；真实producer208/consumer314字段，
含broker/partition/group，计数依状态变化而非输出常数。
Java bytes-consumed与native rxmsg_bytes/wire bytes不同，rebalance为native assignment观测，
Java-only sensors不伪造同名同义。见 [native指标证据](../tests/fixtures/PERF_NATIVE_AUDIT.md)。

### 4.27 Producer Performance

random/file/monotonic payload、Java顺序随机源、key分布、fractional throttle、
warmup/steady-state、事务producer及延迟分位数均有实现。
真实native/Java消息与payload计数见§4.26；native-librdkafka统计来自真实callback，SDK全部numeric快照已由`ec01937`补充，
明确采样时间/缺失状态，不将Java内部sensors伪造为同名同义指标。
事务异常恢复另由§4.16独立fixture验证，不将普通perf smoke等同全部事务语义。
Java Scanner/regex全集与Java-only sensors仍有边界。

### 4.28 End-to-End Latency

已按 Kafka 4.4 `EndToEndLatency` 实现单记录往返延迟入口：必需 bootstrap-server、topic、正数 num-records、producer-acks `1|all` 和非负 record-size；支持非负 record-key-size、num-headers、record-header-key-size，以及允许 `-1` 表示 null header value 的 record-header-size。兼容脚本同时接受 Kafka 4.2 起的 named 参数和已废弃的五/六个 positional 参数，并为后者输出弃用警告。

执行时首先用 librdkafka metadata 检查 topic；缺失时创建单分区、复制因子 1 的 topic。consumer 使用临时 group、关闭自动提交、latest reset、零 fetch wait，并在发送前把所有分区显式定位到当前 high watermark，消除首次 position 解析晚于发送导致漏读的竞态。每轮由 Java `Random(0)` 对齐实现生成 ASCII key/value/ordered headers，FutureProducer 等待 delivery acknowledgement 后立即消费一条消息，逐 byte 校验 key/value/header key/header value/null value，再记录包含生产确认与消费的总 elapsed latency。结束时同步提交 consumer state，输出原版进度行、平均延迟和 50/99/99.9 percentile 文本。

该入口评级为已支持：核心往返与校验语义完整；默认 key size 0、ASCII byte 比较更严、全局 `--command-config` 必填路径、Rust error chain 与 JVM stack 差异为有意差异。

### 4.29 Verifiable Producer

已按 Kafka 4.4 `VerifiableProducer` 实现 system-test JSON Lines 入口。必需 topic；`max-messages=-1` 与 `throughput=-1` 分别表示无限生产和不限速，acks 接受 `-1/0/1`。value 默认使用递增序号，也可输出 `value-prefix.index`；repeating-keys 按 `0..limit-1` 循环。`message-create-time` 按原版累计已运行时间推进 record timestamp。废弃的 `--producer.config` 可单独使用，并与全局 `--command-config` 互斥；属性文件在 bootstrap、acks 和 retries 默认值之后应用，保留 Kafka 源码实际存在的覆盖顺序。

数据面使用 `rdkafka`/librdkafka `FutureProducer` 异步 delivery，不串行等待每条消息。运行期间持续回收已完成任务，避免无限模式积累 task handle；收到终止信号或达到消息上限后等待全部 delivery 完成。输出依次包含 `startup_complete`、每条消息的 `producer_send_success` 或 `producer_send_error`、`shutdown_complete` 和 `tool_data`，成功事件带 key/value/topic/partition/offset，最终统计带 sent、acked、target throughput 与平均实际吞吐。Kafka 3.6.2/4.3.1 集成路径分别覆盖有限消息、value prefix、重复 key、create time 和完整事件链。

该入口评级为已支持：事件字段和成功路径语义已对齐；Rust/librdkafka 错误事件的 exception 类名不是 Java FQCN、吞吐计时与 JVM 调度差异为有意差异；任意 Java producer metrics 不属于该工具事件契约。JSON Lines 是原版 systest 协议。

### 4.30 Verifiable Consumer

已按 Kafka 4.4 `VerifiableConsumer` 实现 system-test JSON Lines 入口。支持 topic、group-id、classic/KIP-848 group protocol、static membership、max-messages、session-timeout、enable-autocommit、close-timeout、reset-policy、assignment-strategy，以及废弃的 `--consumer.config`。输出包含 startup、assignment/revocation、records_consumed、可选 record_data、offsets_committed 与 shutdown 事件。Kafka 3.6.2/4.3.1 集成路径覆盖有限消息与 verbose 记录闭环。

该入口评级为已支持：事件字段与核心配置语义已落地；Java assignor 全限定名映射到 librdkafka 策略名，异常类名与 rebalance 回调精度为有意差异。

### 4.31 Replica Verification

每broker Fetch（replica_id=-2）、batch offset/CRC比较与max-lag报告有真实RF2/ISR2数据。
`1162d75`完成offset mismatch非零Result传播/清理、有效CRC差异诊断继续、
magic/length/overflow错误无panic验收；`9ae9a6c`补原版TopicFilter整串matches、
逗号并集/空格/首尾引号规范化，实际Fetch选择与Java一致。
见 [faults](../tests/fixtures/REPLICA_FAULTS.md)、
[topic selection](../tests/fixtures/REPLICA_TOPIC_SELECTION.md)。

Rust异步并发替代Java线程barrier；Rust/Java regex方言仍非全等。
offset故障中原版JVM System.exit触发shutdown join挂起，oracle-only强制清理明确记录，
不写成原版优雅exit1；Rust错误退出/清理必须无需强杀。

### 4.32 Dump Log

原生解析magic2与magic0/1、gzip/Xerial Snappy/LZ4/Zstd（依格式适用）、
CRC/截断/畸形长度、索引/snapshot/control与五类专用decoder。
`93136ab`已修五类帮助且真实--help断言，不能再列"not implemented natively"残差。
`e215791`矩阵现为94官方JAR record/version cases加一个单列source-derived
UnregisterControllerRecord，384正常/截断/未知/legacy/Share检查。
六类group Share、两类state Share各rich/default、tombstone及损坏key/value/超大长度，
32次原版DumpLogSegments逐字段比较；source-derived不冒充JAR oracle，
有限版本/字段组合不能扩为所有未来schema已验收。
源schema固定Apache Kafka `89ccd6a1260130e1a5ea83a0aa98a7d397482ace`，
生成步骤/Apache2声明保留，见 [offline资产](../tests/fixtures/README.offline.md)。

`883d490`产品/`695b143`fixture补四类内置key/value decoder：
当前tools.api及旧kafka.serializer的String/Integer/Long/Default。
Default返回raw bytes，并无该inventory的官方ByteArrayDecoder类；
明确短名为原生别名。77实际4.3.1/3.6.2 cases覆盖magic0/1/2及适用压缩、
符号极值/尾字节/短输入/UTF-8；整数读前4/8字节，短输入错误而不panic。
保留原生显式null、确定性signed byte array，与Java省略null/[B@identity显示不同。
有限allowlist，不加载任意Java类或custom.StringDecoder后缀伪支持。
见 [内置decoder证据](../tests/fixtures/DUMP_BUILTIN_DECODERS.md)。

### 4.33 Storage

random-uuid、info与format由Rust二进制执行；format写真正Kafka二进制bootstrap.checkpoint，
不以residual JSON/文件存在作为完成。feature/voter/SCRAM引导记录复用实际编码，
官方reader解析并真实启动static/standalone/initial三类节点，双SCRAM登录有证据。
重复user/mechanism、弱iterations、非法salt/base64等负路径及写入失败保护已覆盖，
避免误导已格式化状态。

`9febc43`三controller同voter初始化、Rust format新节点加入既有quorum，
observer→voter/catchup/重启及依赖新voter的多数派实际写入；
`0f9c5a4`原生version-mapping/feature-dependencies并与官方4.3.1差分，
streams.version默认值自4.2-IV1（metadata29）起适用。
支持production format至4.3-IV0、保守默认3.6-IV2；experimental4.4 format拒绝，
不能把未来离线映射表当实际启动验收。
见 [offline reader/启动](../tests/fixtures/README.offline.md)、
[mapping oracle](../tests/fixtures/verify_storage_mapping.py)、
[quorum fixture](../tests/fixtures/verify_storage_quorum.py)。
有限版本边界继续披露；不依赖运行时Java/Python或官方storage代执行。

## 5. 全局行为差异

| 项目 | Apache Kafka 原版 | kafka-cli |
|---|---|---|
| 运行时 | JVM/Scala/Java | Rust 原生二进制 |
| Kafka 客户端 | Apache Java client | `rdkafka`/librdkafka 为主，少数路径为 `krafka` |
| 输出 | 各脚本分别定义纯文本 | 统一 `comfy-table` 表格或稳定 JSON envelope |
| 破坏性操作 | 不同工具行为不一致，部分交互确认 | 原生子命令多数先预览并要求 `--execute`；兼容入口保留原版立即执行动作，ACL remove 用 `--force` |
| 动作语法 | 常见 `--list`、`--describe` flag | 原生子命令；兼容入口会改写部分旧 flag |
| 配置文件 | Java properties | 支持 Java-compatible properties，并映射常见 librdkafka key |
| Java 插件 | formatter、reader、deserializer 可加载类 | 不加载 JVM 类；原生实现默认 reader/formatter 与 StringDeserializer |
| 超时 | 各工具分别定义 | 全局 `--timeout-ms`，部分命令有原版语义差异 |

JSON 输出是本项目扩展，不属于原版 Bash 输出兼容。所有管理结果集和 mutation 结果均通过统一输出层生成，表格由 `comfy-table` 渲染，JSON 使用稳定 envelope。producer/consumer 的记录流、reset-offsets 的 CSV 导出，以及 consumer `--skip-message-on-error` 诊断仍有意使用 stdout/stderr 流，不属于表格结果集。项目当前不支持 YAML 输出。

## 6. 客户端实现架构

推荐并正在采用的依赖边界：

1. `rdkafka`：主要 API。它是 librdkafka 的安全 Rust 封装，并非另一套 Kafka 实现；普通 Consumer/Producer/Verifiable Consumer Performance、metadata 与 watermark 查询也直接使用该路径。
2. `rdkafka-sys`：只包装 `rdkafka` 尚未暴露的 librdkafka Admin API，例如 leader election、部分 group offset/config API。
3. `krafka`：当前仍用于 API versions、unregister、部分 reassignment/log-dir 协议路径，以及 librdkafka 无法表达的 tiered OffsetSpec、全类型 Groups 列表、Share Group Admin API、Console/Verifiable/Performance Share Consumer 数据面、Replica Verification 的 per-broker Fetch（`replica_id=-2`）、StreamsGroupDescribe API 89、Kafka 4.4 Assigning/Reconciling group state 与 consumer protocol epoch。ACL常用C路径之外保留新枚举/错误校验的Rust协议fallback；显式topics分页也走Rust API75。为确保认证、重试、协议协商和错误行为一致，应继续迁移可由 librdkafka 表达的路径，必要协议 fallback 则保留清晰边界。

共享认证已有实测TLS/mTLS、PLAIN/SCRAM、token、原生JKS/JCEKS/PKCS12内存身份、
inline/encrypted PEM及有限私钥算法；见[auth](../tests/fixtures/kafka-auth/README.md)、
[身份材料边界](../tests/fixtures/kafka-jks/README.md)、[算法](../tests/fixtures/kafka-jks/NATIVE_KEY_ALGORITHMS.md)。
OAuth内置有限flow与GSSAPI真实KDC/续期/slow证据另见顶部，不再列为仅审计或未验证机制。
这些是逐项原生实现与指定构建实测，不由格式名字推断任意bag/算法、服务端TLS策略、Java插件或鉴权笛卡尔积等价。

不建议全量直接使用 `rdkafka-sys`：它与 `rdkafka` 使用同一个 librdkafka，但会把 C 指针、回调、队列和资源生命周期全部暴露为 `unsafe`，不会获得额外协议权威性。

## 7. 测试与验证现状

本次文档提交不重复运行cargo或全量集成；不汇总不同时点测试数，不发布新通过总数/覆盖率。
当前master实际测试资产包括：

| 范围 | 当前测试文件 / 证据 |
|---|---|
| 普通与离线 | `cli.rs`、`offline_tools.rs`、`legacy_dump.rs`、`decoder_versions.rs`、`storage_mapping.rs`、`topic_partition_limit.rs`、`dump_help.rs`、`dump_builtin_decoders.rs` |
| 基础live矩阵 | `kafka_3_integration.rs`、`kafka_4_integration.rs`、`kafka_4_depth_integration.rs`、`kafka_full_integration.rs` |
| auth/JKS/秘密 | `auth_config_audit.rs`、`config_secret_redaction.rs`、`kafka_auth_integration.rs`、`kafka_mtls_integration.rs`、token/token_mtls/controller_token及`kafka_jks_integration.rs` |
| Share / perf | `kafka_share_completion_integration.rs`、`kafka_share_partial_integration.rs`、`kafka_share_perf_options_integration.rs`、`perf_date_java_integration.rs`、`kafka_perf_native_integration.rs`、`kafka_share_offsets_integration.rs`、`kafka_share_extended_integration.rs` |
| 本轮运维残差 | `kafka_delete_records_integration.rs`、`kafka_replica_faults_integration.rs`、`kafka_log_dirs_integration.rs`、`kafka_topic_pagination_integration.rs`、`kafka_tiered_offsets_integration.rs`及多broker unclean脚本 |
| 状态恢复 | `kafka_transactions_recovery_integration.rs`、`kafka_streams_recovery_integration.rs`、`kafka_classic_streams_reset_integration.rs`、`kafka_streams_topology_v1_integration.rs` |

以上文件位于 [tests](../tests)；ignored wrapper存在不等于已执行。
真实本地通过场景、版本、构建与复现步骤以顶部最新证据、§4及独立审计为准。
多broker、mTLS、SASL、token、原版差分、异常帧已存在指定实测，
不能再笼统写“集成只有单broker/未测鉴权/没有官方差分”。
仍未覆盖完整版本×动作×权限组合、真实ARM64全功能及未验证版本/配置/权限；
features实际level改变已有独立有限读回，不能泛化所有metadata可逆。完整图/tiered/unclean与日期等按各自证据保留边界。

父工作区已报告checkpoint `a21000b`：
`cargo test --locked --all-features --lib --tests` 为 **484 passed / 0 failed / 45 ignored**，
其中 **405 library**；严格all-target/all-feature Clippy exit0。
这只证明该checkpoint的执行结果，后续`f11ae47`新增4.4 Share ignored wrapper，
不能将这个旧数值当作当前最终通过总数或覆盖率；最新检查点见顶部，仍不是最终树全矩阵。

## 8. CI 与发布目标

当前workflow配置fmt/Clippy/测试、glibc和双musl交付检查及各专项fixture。
本次仅核对配置合入，**未查询本轮远程run，不宣称已跑或全绿**：
DeleteRecords `4951425`、log dirs `ec8d169`、Share选项 `adf131b`/`b176f3b`、
分页 `26a549f`、JKS `704be88`、事务 `c115af3`、Streams `981cdf7`、
经典reset `e9db915`、Share offsets `e4e5f86`、4.4 topology/官方archive核验 `d248793`、4.4 Share `5afa59c`。Apache checksum脚本四测试及实际4.4包SHA验证已本地通过；先前replica/perf等配置也不因此成为当前提交已执行证据。

§11保留旧提交/旧CI记录，仅证明其当时范围，不能证明新master的全部专项通过。
历史主工作区普通回归486 passed/0 failed/47 ignored、严格Clippy/fmt曾通过。
[最终本地交付](NATIVE_DELIVERY_39c281f.md)绑定source `39c281f`：Rust1.88 native检查/实际debug构建、
690 tracked文件、包内依赖、33aliases及191包/412许可项通过；归档sidecar父工作区也已独立复核。
这是历史native debug而非最新release/bundled/musl证明。最新source/MSRV归档收口中，远程CI/musl/ARM真实运行待授权推送。
v0.1.2 release仍为旧代码，新增功能不能按
“已发布包可用”交付；本次不打tag、不发布、不在本地构建musl。
正式glibc/x86_64 musl/aarch64 musl包、别名/许可/源码完整性及旧环境启动需各自实际验收；
交叉编译/QEMU smoke不等于真实ARM64全功能运行。

## 9. 建议的后续优先级

1. OAuth/GSS/charset有限队列已按顶部证据收口；最新source/MSRV归档仍在收口，远程运行与正式发布须另行授权/验收。
2. G7/Share corpus/四类内置decoder及4.4完整图、tiered、unclean已按有限证据收口。
   features独立oracle/实际level变更及4.4 Share扩展已有独立有限V，不得由storage映射或schema推断未来版本完成。
3. Java regex、任意locale/完整历法和任意插件继续明确边界；本轮不扩产品范围。
   原生指标可以完善，Java内部sensors不能伪造同名同义。
4. 继续保留原版允许exit0的逐partition/目录错误与reset安全差异；
   不因exit0推断mutation成功，也不机械改成非零。

## 10. 最终评估

可以表述为“识别39个Kafka CLI兼容入口的Rust工具”，并附旧33矩阵及新增六项独立证据。
39/44的名称计数不代表功能完成率，不宣称100%兼容。旧17/16评级与400测试统计
仅属于历史，不作为当前仪表盘。完整逐动作表以
[独立能力证据审计](CAPABILITY_EVIDENCE_AUDIT.md)为准。

### 10.1 当前安全/兼容差异

- 经典Streams reset已合入，不再列待交付；15组策略与四组stale force证据见§4.22。
  force dry-run也驱逐成员。internal allowlist非法时Rust先验证、零offset/topic副作用，
  Java先commit再报错；重复CSV/负offset亦有显式安全差异。
- DeleteRecords逐partition、log dirs目录级、group/Streams offset删除等错误可遵循原版exit0，
  必须检查行内错误；log dirs顶层/传输错误和事务所有权查询失败不能假成功。
- Rust/Java regex、任意locale/完整历法、任意Java插件及Java内部sensors边界继续保留。
  G7帮助已修；内置decoder的raw数组/显式null显示差异见§4.32。

### 10.2 逐入口验收结论

下表保留旧33入口导航；新增六项见§3.1。“已验证”均限定独立证据的真实场景，不等于全入口全选项验收。

| 入口 | 当前验收与保留边界 |
|---|---|
| topics | 常用CRUD/副本过滤；API75显式分页真实4.3.1/Java差分，旧3.6.2明确拒绝 |
| console-producer | 真实生产/配置优先级；任意Java reader不加载 |
| producer-perf-test | payload/事务/吞吐与实际完整numeric快照；Java-only sensors/regex全集有边界 |
| e2e-latency | 实际生产消费往返/字节校验；非逐字Java异常 |
| verifiable-producer | delivery/结束事件与配置；完整故障/版本组合未穷尽 |
| console-consumer | 实际消费/formatter/鉴权；任意Java类不加载 |
| console-share-consumer | 真实ShareFetch/ack/formatter；服务端版本/全部properties有限 |
| share-consumer-perf-test | 真实fetch/socket请求与setsockopt、吞吐/CSV；Java sensors/locale有限 |
| consumer-perf-test | 真实native stats全部numeric字段；固定US日期33,280 Java差分/八时区；范围外历法/locale显式边界 |
| verifiable-share-consumer | 真async有界回调/drain、部分成功/错误；全pattern版本组合未穷尽 |
| verifiable-consumer | classic/KIP-848代表事件；全rebalance/任意assignor不等价 |
| replica-verification | RF2数据、offset/CRC/畸形故障、topic全串规范化；regex方言边界 |
| dump-log | 五类decoder含Share矩阵、四内置key/value类、magic0/1压缩/损坏；source-derived/未知版本及显示差异分开 |
| storage | 真checkpoint官方reader/真启动/SCRAM/quorum加入/映射依赖；有限release |
| consumer-groups | 常用管理/reset读回、逐partition错误；时间/多group全故障非全量 |
| groups | 四实际活跃类型、13组本入口native/Java type/protocol/shortcut集合一致；有限4.3.1场景 |
| share-groups | 4.3四策略/offset删除、active/非法输入/确认后不重投与reset重放；4.4六追加目标/双向CSV/Classic commit8初始化absent Share已读回，保留缺offset安全差异 |
| streams-groups | 真应用恢复；4.4/v1完整11节点图对Java/DSL与停app/续处理，4.3拒绝；内存plugin非broker重启持久 |
| streams-application-reset | 15组策略、CSV scope与stale force四组合；allowlist/force/CSV安全差异保留 |
| configs | broker/controller真实配置/SCRAM写入登录；controller查询API48/50服务端限制 |
| client-metrics | subscription资源CRUD；不等于JMX/telemetry数值采集 |
| features | E31独立双版本映射与有限真实level变更读回；不保证任意metadata可逆或未来release映射 |
| transactions | 真abort/fencing/orphan恢复与API65/66失败处理；非全部多broker组合 |
| metadata-quorum | 多controller真实增删/加入/重启/多数派写；服务端版本前提 |
| delegation-tokens | 真实issuer生命周期/token登录/mTLS/controller；token管理请求按服务端拒绝 |
| get-offsets | 实际4.3.1 offload/local eviction/remote read、六spec与Java一致；非所有云插件/故障/版本 |
| acls | broker/controller/旧版、新枚举和真实授权；2PC ACL不证明2PC执行 |
| reassign-partitions | 真跨broker/logdir迁移/取消/重启/throttle；controller需broker输入 |
| delete-records | 真-1 highwater/非负offset与混合错误；行内错误可exit0 |
| leader-election | preferred与实际RF2 unclean选主/LEO2→1数据边界；指定4.3.1故障序，非全部权限/版本 |
| log-dirs | 真空/非空/失败目录、顶层/传输故障；目录错误可exit0 |
| broker-api-versions | 真实API/鉴权及显式broker1/missing999拒绝；原生选择契约，未来范围非完整矩阵 |
| cluster | broker/controller ID/fenced/unregister；旧endpoint版本限制 |

## 11. librdkafka 对齐变更记录

| 日期 | 功能 | 结果 | 验证 |
|---|---|---|---|
| 2026-08-03 | ACL Create/Describe/Delete | 从手写 Kafka 协议迁移到 librdkafka Admin FFI；不支持的 Delegation Token 资源改为明确报错 | Clippy、48 个普通测试、Kafka 3.6.2 与 Kafka 4.3.1 集成测试通过 |
| 2026-08-03 | User SCRAM credential | 新增 `configs` users entity 的 SCRAM-SHA-256/512 describe、upsert、delete；CI 集成测试改用 bundled OpenSSL librdkafka | Clippy、50 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 集成测试通过 |
| 2026-08-03 | Cluster endpoints | `cluster list-endpoints` 从独立协议客户端迁移到 librdkafka metadata API | 既有 Kafka 3.6.2 与 Kafka 4.3.1 cluster 集成覆盖 |
| 2026-08-03 | Topic ID describe | 使用 librdkafka `DescribeTopics` 获取 topic UUID；describe 新增 `--topic-id`，表格和 JSON 输出携带 topic ID | Clippy、50 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 名称/ID 闭环集成测试通过 |
| 2026-08-03 | Get Offsets ListOffsets | earliest、latest、timestamp 全部迁移至 librdkafka `ListOffsets`，新增 max-timestamp 及 `-1/-2/-3` 原版别名，输出 timestamp | Clippy、52 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 集成测试通过 |
| 2026-08-03 | Consumer Group list | 从旧同步 group-list API 迁移到 librdkafka `ListConsumerGroups` Admin API，新增 Kafka 原版 `--state` 与 `--type` 可选过滤 | Clippy、53 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 集成测试通过 |
| 2026-08-03 | Consumer Group describe | state/members 从旧 group-list API 迁移到 librdkafka `DescribeConsumerGroups`；解码 current/target member assignment，并输出 type、assignor、coordinator | Clippy、53 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 state/members 集成测试通过 |
| 2026-08-03 | Consumer Group reset write | reset-offsets 从 consumer synchronous commit 迁移到 librdkafka `AlterConsumerGroupOffsets` Admin API，保留安全预览和所有 reset target 算法 | Clippy、53 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 reset/describe 闭环集成测试通过 |
| 2026-08-03 | Describe Cluster | cluster ID 与 endpoint 查询统一迁移到 librdkafka `DescribeCluster` Admin API，新增 rack 与 controller 输出 | Clippy、53 个普通测试、bundled Kafka 3.6.2 与 Kafka 4.3.1 cluster 集成测试通过 |
| 2026-08-03 | Topic default replication factor | create 未指定 `--replication-factor` 时使用 librdkafka `-1` sentinel，交由 broker 的 default.replication.factor 决定 | Topic create 单元路径及 Kafka 3.6.2/4.3.1 集成测试 |
| 2026-08-03 | Consumer Group 批量目标 | describe 的 offsets/state/members 视图及 delete 支持重复 `--group` 与 `--all-groups`；all-groups 通过 librdkafka `ListConsumerGroups` 解析目标 | Clippy、53 个普通测试、bundled Kafka 4.3.1 批量 describe/delete 集成测试通过 |
| 2026-08-03 | Consumer Group 批量 reset | reset-offsets 支持重复 group/topic、all-groups、all-topics 和显式 dry-run；预览改为统一表格/JSON 输出，执行仍使用 librdkafka `AlterConsumerGroupOffsets` | Clippy、53 个普通测试、bundled Kafka 4.3.1 all-groups/all-topics 集成测试通过 |
| 2026-08-03 | Leader Election JSON 批量目标 | 新增原版 `--path-to-json-file` 格式，校验空列表、非法/重复 partition；librdkafka `ElectLeaders` FFI 从单目标扩展为 partition list，预览改为统一结构化输出 | Clippy、54 个普通测试、bundled Kafka 4.3.1 单目标/批量目标集成测试通过 |
| 2026-08-03 | Consumer Group reset CSV | 新增原版 `--export`/`--from-file` 无表头 CSV；支持单 group 三列与多 group 四列格式、CSV 转义、重复/选择范围校验和 offset 边界调整，执行复用 librdkafka `AlterConsumerGroupOffsets` | Clippy、55 个普通测试、bundled Kafka 4.3.1 export→import→execute 集成闭环通过 |
| 2026-08-03 | Console Producer 主要参数 | 新增 sync/默认 async 发送模式，并将 batch、retries/backoff、linger、request timeout、metadata expiry、buffer memory、socket buffer 等原版参数映射到 librdkafka；补充原版 acks/compression 参数名 | Clippy、56 个普通测试、bundled Kafka 4.3.1 sync 调优参数与默认 async 发送/消费闭环通过 |
| 2026-08-03 | Console Consumer librdkafka 选项 | 新增 include 正则订阅、空闲 timeout、isolation level 和 skip-message-on-error；修正手工 partition 无 offset 时默认为 latest，command-property 保持最高优先级 | Clippy、57 个普通测试、bundled Kafka 4.3.1 include/read_committed/timeout 参数消费闭环通过 |
| 2026-08-03 | Configs add-config-file | 新增原版 Java properties `--add-config-file`，与 add-config 互斥并复用 librdkafka IncrementalAlterConfigs；普通配置变更预览改为统一表格/JSON | Clippy、58 个普通测试、bundled Kafka 4.3.1 properties 文件 add/delete 闭环通过 |
| 2026-08-03 | Configs 全实体与 `--all` | describe 的 entity-name 改为可选，topic/broker/group 分别通过 librdkafka metadata/ListConsumerGroups 枚举；默认过滤为动态配置，`--all` 返回继承/静态/默认配置并输出 entity/source | Clippy、59 个普通测试、bundled Kafka 4.3.1 全 topic 枚举及 all config 集成测试通过 |
| 2026-08-03 | Consumer Group validate-regex | 新增无需 broker 的结构化正则校验子命令，并为 kafka-consumer-groups 兼容入口改写原版 `--validate-regex` | Clippy、61 个普通测试（含无 bootstrap CLI 测试）通过 |
| 2026-08-03 | Consumer Group verbose | offset verbose 输出 librdkafka committed leader epoch；members verbose 输出 current/target assignment，普通视图只显示 partition 数量；明确 group/member epoch 未由 librdkafka 2.12 暴露 | Clippy、61 个普通测试、bundled Kafka 4.3.1 verbose offsets/members 集成测试通过 |
| 2026-08-03 | Consumer Group reset partition selector | reset-offsets 新增原版 `topic:partition,partition` 选择语法，校验负数、重复和不存在 partition；规划及执行继续使用 librdkafka metadata/ListOffsets/AlterConsumerGroupOffsets | Clippy、62 个普通测试、bundled Kafka 4.3.1 单 partition JSON 规划集成测试通过 |
| 2026-08-03 | Consumer Group delete-offsets 批量 topic | delete-offsets 支持重复 topic 与 `topic:partition,partition`，校验不存在 partition；librdkafka DeleteConsumerGroupOffsets FFI 扩展为跨 topic partition list，预览改用统一表格/JSON | Clippy、62 个普通测试、bundled Kafka 4.3.1 跨 topic 删除集成测试通过 |
| 2026-08-03 | Consumer Group 二次语义审计 | reset-offsets 仅处理 Empty/Dead/不存在的 group，活动组写入结构化 errors；无 committed topic 的 group 不再中断批次；重复 topic selector 合并；group delete 统一 table/JSON 结果 | Clippy、66 个普通测试、Kafka 4.3.1 active-group/重复 selector/delete JSON 集成测试通过 |
| 2026-08-03 | 管理结果结构化输出 | Topics create/alter/delete、SCRAM alter、ACL add/remove、delete-records 统一接入 `comfy-table`/JSON envelope；ACL FFI 不再直接写 stderr，逐请求错误进入 envelope | Clippy、66 个普通测试、Kafka 4.3.1 Topics/SCRAM/ACL/delete-records JSON 集成测试通过 |
| 2026-08-03 | 非流式输出闭环 | Reassignment execute/cancel、cluster unregister 及 Topics no-op 结果接入统一 mutation table/JSON；生产/消费流和 CSV 保持专用流格式 | Clippy、66 个普通测试、Kafka 4.3.1 reassignment/unregister JSON 集成测试通过 |
| 2026-08-03 | 参数与 panic 路径复审 | reset-offsets 在任何 broker 请求前校验 reset scenario；移除 consume、group dispatch、user config 枚举路径的生产代码 `expect!/unreachable!` | all-features Clippy、67 个普通测试通过 |
| 2026-08-03 | Reassignment partial failure | execute/cancel 将 top-level 和 partition error 映射到具体 mutation 行；AlterReplicaLogDirs 错误包含 broker/topic/partition，不再只返回汇总数量 | all-features Clippy、67 个普通测试、Kafka 4.3.1 失败请求 JSON 与非零退出码集成测试通过 |
| 2026-08-03 | Console 默认 reader/formatter property | 完整实现原版默认 LineMessageReader 的 8 个解析属性，以及 DefaultMessageFormatter 的 12 个输出属性；保留 header 顺序/重复 key 和原始消息 bytes，Java class/deserializer 明确 unsupported | all-features Clippy、69 个普通测试、Kafka 4.3.1 header/key/null/separator 数据闭环通过 |
| 2026-08-03 | Reassignment 安全与限流 | execute 新增 additional 全局活动迁移保护、复制因子变化保护，以及 inter-broker/log-dir throttle；topic/broker throttle 由 librdkafka IncrementalAlterConfigs 写入，并合并已有迁移计算限流副本集合 | all-features Clippy、73 个普通测试通过；Kafka 4.3.1 与 musl 由当前 CI 验证 |
| 2026-08-03 | Reassignment throttle 生命周期 | verify 同时核对全局活动 partition reassignment 与目标 future log-dir replica，结束后清理目标 topic、集群及计划 broker 的全部 throttle；cancel 成功后同样清理，preserve-throttles 可显式保留 | all-features Clippy、73 个普通测试通过；Kafka 4.3.1 集成增加设置→describe→verify→清理闭环 |
| 2026-08-03 | Client quota entities | configs 新增 users/clients/ips quota、user+client 复合实体和 default entity；Describe/AlterClientQuotas API 48/49 负责查询、写入、删除校验和 controller 路由；user describe 同时合并 quota 与 SCRAM | all-features Clippy、76 个普通测试、Kafka 3.6.2/4.3.1 client/user+client/default IP 设置→查询→删除闭环及双 musl CI 通过 |
| 2026-08-03 | Broker logger 与 client metrics configs | 新增 ConfigResource type 8/16；broker logger 直连指定 broker，client metrics 使用 API 74 枚举并由 controller 处理增量修改，所有结果进入统一 table/JSON envelope | all-features Clippy、76 个普通测试、Kafka 3.6.2/4.3.1 设置→查询/枚举→删除闭环及双 musl CI 通过 |
| 2026-08-03 | Broker default config entity | `configs` 使用空名称 ConfigResource 支持 broker `--entity-default` 的 describe/add/delete，并按动态默认 broker source 过滤结果 | 76 个普通测试、Kafka 3.6.2/4.3.1 设置→查询→删除闭环、glibc release 及 x86_64/aarch64 musl CI 全部通过 |
| 2026-08-03 | Fenced broker endpoints | `cluster list-endpoints --include-fenced-brokers` 使用 DescribeCluster v2 返回 fenced 状态；默认路径仍使用 librdkafka，表格对齐原版 STATE/ENDPOINT_TYPE 列 | 77 个普通测试、Kafka 4.3.1 实际协议请求、Kafka 3.6.2 回归及双 musl CI 全部通过 |
| 2026-08-04 | kafka-cluster 入口语法 | cluster ID 的规范子命令改为原版 `cluster-id` 并保留 `id` 别名；补齐全局 `-b/-c` 和 unregister `-i` | 74 个单元测试、5 个 CLI 测试（含真实 `kafka-cluster.sh` symlink 启动）、Kafka 3.6.2/4.3.1 及双 musl CI 全部通过 |
| 2026-08-04 | kafka-log-dirs 动作语法 | 接受原版必需的 `--describe` 动作 flag，同时保留原生无动作 flag 的简洁调用 | 74 个单元测试、6 个 CLI 测试（含真实 `kafka-log-dirs.sh` symlink 启动）、Kafka 4.3.1 原版语法请求、Kafka 3.6.2 及双 musl CI 全部通过 |
| 2026-08-04 | 兼容入口 mutation 语义 | legacy rewrite 对 groups delete/delete-offsets、configs alter、ACL add、reassignment execute/cancel 自动保留立即执行；ACL remove 接受 `--force` | 77 个单元测试逐动作核对、7 个 CLI 测试（真实 configs alias 验证非 PREVIEW）、Kafka 3.6.2/4.3.1 及双 musl CI 全部通过 |
| 2026-08-04 | 单动作 mutation 兼容语义 | `kafka-delete-records.sh`、`kafka-leader-election.sh` 和 `kafka-cluster.sh unregister` 自动进入执行路径；原生子命令继续要求 `--execute` | 78 个单元测试、7 个 CLI 测试、Kafka 3.6.2/4.3.1、bundled glibc 及 x86_64/aarch64 musl CI 全部通过 |
| 2026-08-04 | Console component config | producer `--reader-config` 与 consumer `--formatter-config` 加载 Java properties，重复命令行 property 覆盖文件值；兼容入口补齐 leader election `--admin.config` 和 cluster `--config` 废弃别名 | 80 个单元测试、7 个 CLI 测试、Kafka 4.3.1 实际文件生产消费闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Console producer 参数语义 | 修正 metadata-expiry 映射，新增 max-block 队列等待与 max-partition-memory 覆盖，compression-codec 无值默认 gzip；规范 reader/formatter property 名称并兼容 producer.config/consumer.config | 81 个单元测试、7 个 CLI 测试、Kafka 4.3.1 实际生产消费、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Console consumer 默认语义 | 无显式 group 时生成临时 group 并默认关闭自动提交；校验 group 来源一致性及 group/partition 冲突；offset 支持 earliest/latest/非负整数并要求 partition；对齐 from-beginning、auto.offset.reset 与 isolation 配置优先级 | 85 个单元测试、7 个 CLI 测试、Kafka 4.3.1 重复无 group 消费和命名 offset 闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Console component class 参数 | producer 接受原版默认 `--line-reader` 类名，consumer 接受原版默认 `--formatter` 类名；自定义 JVM class 改为可解析后明确 unsupported，不再作为未知参数失败 | 87 个单元测试、7 个 CLI 测试、Kafka 4.3.1 显式默认 class 生产消费闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Console StringDeserializer | 新增原版 key/value deserializer 参数；默认 formatter 原生支持 Kafka StringDeserializer 及 headers property，formatter property 覆盖 CLI，UTF-8 非法字节按 Java 语义替换；其他 JVM class 明确 unsupported | 89 个单元测试、7 个 CLI 测试、Kafka 4.3.1 StringDeserializer 生产消费闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | CI Node.js 24 与 Zig 供应链 | checkout/setup-java/upload-artifact/rust-cache 升级到 Node.js 24 版本；移除仍使用 Node.js 20 的 setup-zig，改为从官方索引解析固定 Zig 0.15.2、校验 SHA-256 后安装；quota/broker logger 配置传播断言统一使用有界重试 | actionlint 1.7.12 通过；96 个普通测试、Kafka 3.6.2/4.3.1、bundled glibc、x86_64/aarch64 musl 全绿，六个 job 零 annotation |
| 2026-08-04 | Console producer 配置优先级与默认值 | 对齐“显式 CLI > command property/config > 原版脚本默认值”；补齐 acks、batch、retries、backoff、linger、timeout、buffer、client id 等默认值，并将 Java `buffer.memory`、`send.buffer.bytes`、`max.block.ms` 转换为 librdkafka/本地语义 | 91 个单元测试、7 个 CLI 测试、Kafka 4.3.1 property 与显式参数优先级生产闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Console 参数互斥与消费边界 | 废弃/current producer、consumer、reader、formatter property 组合按原版互斥；config 文件旧名与新名继续互斥；修复全局 30 秒超时误注入 consumer，并对齐 max-messages 0/-1 和负 timeout 语义 | 100 个单元测试、7 个 CLI 测试、Kafka 4.3.1 零消息退出、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | Topics 参数与结果语义 | create partition/replication 均支持 broker 默认并严格互斥手工 assignment；按动作拆分参数；alter 支持正则批量；describe 补齐 ID 优先级、if-exists、配置与 replication factor，并接受 partition-size 兼容参数 | 109 个单元测试、7 个 CLI 测试、Kafka 4.3.1 broker 默认 3 partitions/正则 alter/ID/config 闭环、Kafka 3.6.2、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | GetOffsetShell 二次语义审计 | 对齐固定 client ID、Java 末尾空 token、逐 partition 错误和未知 offset；补齐 `-4/-5/-6` 解析，并对 librdkafka 2.12 的执行限制返回明确错误 | 115 个单元测试、7 个 CLI 测试、Kafka 3.6.2/4.3.1、bundled glibc 及双 musl CI 全部通过 |
| 2026-08-04 | musl artifact 运行验证 | x86_64 musl 在 CI runner 原生执行 `--version`/`--help`；aarch64 musl 通过 QEMU user-mode emulator 执行相同 smoke test，不再只依赖 ELF 文件类型 | CI `30840437738` 六个 job 全绿，两种 musl artifact 均成功实际启动 |
| 2026-08-04 | Consumer include 正则后端边界 | 移除 Rust regex 对 `--include` 的异方言预校验，订阅表达式由实际执行查询的 librdkafka POSIX ERE 引擎编译；保留整串锚定 | 116 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加 Rust regex 拒绝但 librdkafka 接受的量词集成用例 |
| 2026-08-04 | ConfigCommand 参数语义复审 | `delete-config` 支持逗号分隔并逐项 trim；新增重复 entity type、broker ID 和 add-config key 字符预校验；确认现有客户端无法真实支持 controller bootstrap | 121 个单元测试、7 个 CLI 测试；Kafka 4.3.1 使用单个逗号列表删除两个 topic config |
| 2026-08-04 | AclCommand 删除过滤语义复审 | 补齐 Match pattern；add 拒绝 Any/Match；remove 精确应用 allow/deny host，principal 缺省时按原版删除资源过滤器匹配的全部 ACL，principal 存在而 operation 缺省时默认 All | 125 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加 Match 查询和双 host 精确删除闭环 |
| 2026-08-04 | AclCommand 批量资源语义复审 | topic/group/transactional-id 改为可重复资源选择；list 支持重复 principal 并在客户端精确过滤，对多个资源过滤器的重叠结果去重；资源、principal 和 host 按原版 trim/去重 | 127 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加三资源批量 add/list/remove 闭环 |
| 2026-08-04 | AclCommand operation/resource 复审 | 直接对齐 Kafka `AclEntry.supportedOperations`；拒绝非法 resource-operation 组合和 consumer-only 的 cluster/transactional-id；TwoPhaseCommit/CreateTokens/DescribeTokens 明确标注 librdkafka 2.12 边界 | 131 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加 Group AlterConfigs 创建、查询、删除闭环 |
| 2026-08-04 | AclCommand add 幂等语义复审 | 按 Kafka 原版在 CreateAcls 前逐资源查询完整 binding 集合，只提交缺失项；重复 operation/host 去重；全量已存在时不发 CreateAcls 并输出 ALREADY_EXISTS 计数 | 133 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加同一 ACL 连续执行两次的幂等闭环 |
| 2026-08-04 | ConfigCommand entity name 复审 | IP entity 在请求前验证为合法 IP 或可解析主机名；alter 拒绝空 `--entity-name` 并要求显式使用 `--entity-default` | 136 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加命名 IP quota 设置→查询→删除闭环；CI `30845027506` 六项全绿 |
| 2026-08-04 | Broker logger describe 前置校验 | 未指定 entity name 时在创建协议客户端前拒绝，与 Kafka `ConfigCommandOptions.checkArgs` 一致 | 137 个单元测试、7 个 CLI 测试；Kafka 3.6.2/4.3.1、bundled glibc 及双 musl CI `30845347757` 全部通过 |
| 2026-08-04 | ConfigCommand 逐 entity selector | 补齐八类原版专用 entity flags 和四类 defaults flags；user/client quota 可混合默认与命名实体；兼容入口把通用 type/name/default 按原版位置配对重写 | 141 个单元测试、7 个 CLI 测试；Kafka 4.3.1 默认 user + 命名 client 设置→查询→删除闭环；CI `30845939866` 六项全绿 |
| 2026-08-04 | ConfigCommand 分组 config 值 | 新增专用 add-config 解析器，支持逗号列表、方括号分组、空值、括号内等号和重复 key 后值覆盖；SCRAM 接受 parser 规范化后的 credential body | 146 个单元测试、7 个 CLI 测试；Kafka 4.3.1 `cleanup.policy=[compact,delete]` 闭环及 Kafka 3.6.2 SCRAM 回归；CI `30846507492` 六项全绿 |
| 2026-08-04 | ConsumerGroup 原版 timeout | groups 命令域新增 `--timeout`，覆盖 Admin 请求与 group 稳定等待；保留原生全局 `--timeout-ms` | 147 个单元测试、7 个 CLI 测试；Kafka 4.3.1 `groups list --timeout 5000` 实际请求；CI `30846952761` 六项全绿 |
| 2026-08-04 | ConsumerGroup Kafka 4 状态过滤 | `Assigning`/`Reconciling` 通过 ListGroups v5 + ConsumerGroupDescribe 协议 fallback 补齐；旧五状态继续走 librdkafka；确认 `NotReady` 与 Share/Streams 不属于原版 consumer-groups 合法过滤集合 | 149 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加 Assigning 实际请求；与 Kafka 4.4 源码差分核对；CI `30848089820` 六项全绿 |
| 2026-08-04 | ConsumerGroup verbose epoch | state verbose 合并 group/target assignment epoch，members verbose 合并 member/target epoch；librdkafka 继续提供 coordinator、assignment 与成员主体，协议结果只补缺失字段 | 151 个单元测试、7 个 CLI 测试；Kafka 4.3.1 增加 state/members verbose 列断言；CI `30848663059` 六项全绿 |
| 2026-08-04 | ConsumerGroup migration member | ConsumerGroupDescribe member type 映射为三态 upgraded；仅当同一 group 同时存在 classic 与 consumer protocol 成员时，verbose members 按原版增加 `UPGRADED` 列 | 153 个单元测试、7 个 CLI 测试；迁移组动态列与 unknown 边界由单元测试覆盖；CI `30849285517` 六项全绿 |
| 2026-08-04 | Console Consumer leader epoch | DefaultMessageFormatter `print.epoch` 从固定 `NOT_PRESENT` 改为调用公开 librdkafka message leader epoch API；负 sentinel 仍映射为原版缺失值 | 155 个单元测试、7 个 CLI 测试；Kafka 4.3.1 formatter 数据闭环新增非 `NOT_PRESENT` epoch 断言；CI `30849763389` 六项全绿 |
| 2026-08-04 | Get Offsets tiered specs | `-4/-5/-6` 从解析后能力错误升级为 ListOffsets v11 协议 fallback；普通 spec 保持 librdkafka，逐 partition error/unknown offset 语义保持一致 | 156 个单元测试、7 个 CLI 测试；Kafka 4.3.1 实际请求 earliest-local/latest-tiered/earliest-pending-upload；CI `30850201584` 六项全绿 |
| 2026-08-04 | Client Metrics 独立入口 | 新增 `kafka client-metrics` 和 `kafka-client-metrics.sh`；完整实现 list/describe/alter/delete、Kafka UUID generate-name、interval/match/metrics 与空值删除语义，复用 API 74/32/44 后端 | 159 个单元测试、8 个 CLI 测试；Kafka 4.3.1 设置→list→describe→delete 闭环；CI `30851053389` 六项全绿 |
| 2026-08-04 | Kafka Features 入口 | 新增 `kafka features` 和 `kafka-features.sh`；实现六个原版动作、指定 node describe、UpdateFeatures v0/v1 dry-run/更新，以及按 Kafka 4.4 源码对齐的 metadata/production feature 离线映射 | 163 个单元测试、9 个 CLI 测试；Kafka 4.3.1 任意/指定 node describe 与 metadata upgrade dry-run；CI `30851984283` 六项全绿 |
| 2026-08-04 | Kafka Transactions 入口 | 新增 `kafka transactions` 和 `kafka-transactions.sh`；实现 list、describe、describe-producers、abort、find-hanging、forceTerminateTransaction，保留 coordinator、指定 broker、两类 abort spec 和 producer fencing 语义 | 176 个单元测试、10 个 CLI 测试；Kafka 4.3.1 list/指定 broker producer state/find-hanging；CI `30853525172` 六项全绿 |
| 2026-08-04 | Kafka Metadata Quorum 入口 | 新增 `kafka metadata-quorum` 和 `kafka-metadata-quorum.sh`；实现 status/replication、add/remove controller，补足 DescribeQuorum v2 codec 和 Add/RemoveRaftVoter API 80/81 | 183 个单元测试、11 个 CLI 测试；CI `30854327394` 六个 job 全绿，Kafka 4.3.1 验证 status/replication/remove dry-run |
| 2026-08-04 | Kafka Delegation Tokens 入口 | 新增 `kafka delegation-tokens` 和 `kafka-delegation-tokens.sh`；实现 create/renew/expire/describe、v3 owner/requester、renewer、标准 Base64 HMAC 和 `-1` period sentinel | 189 个单元测试、12 个 CLI 测试；CI `30854931372` 六个 job 全绿，Kafka 4.3.1 验证 PLAINTEXT 安全拒绝边界 |
| 2026-08-04 | Kafka Groups 入口 | 新增 `kafka all-groups` 和 `kafka-groups.sh`；实现全类型 list、group-type/protocol 组合过滤及 consumer/share/streams 快捷过滤，使用 ListGroups v5 保留 Share/Streams | 196 个单元测试、13 个 CLI 测试；CI `30855676975` 六个 job 全绿，Kafka 3.6.2/4.3.1 实际请求通过 |
| 2026-08-04 | Kafka Share Groups 入口 | 新增 `kafka share-groups` 和 `kafka-share-groups.sh`；实现 list/describe/delete/reset-offsets/delete-offsets，使用 API 77/90/91/92 对齐 Kafka 4.4，并修正未知 flexible API header 边界 | 202 个单元测试、14 个 CLI 测试；CI `30857219313` 六个 job 全绿，Kafka 4.3.1 真实 ShareConsumer 与五动作闭环、Kafka 3.6.2 回归通过 |
| 2026-08-04 | Kafka Streams Groups 入口 | 新增 `kafka streams-groups` 和 `kafka-streams-groups.sh`；实现 list/describe/delete/reset-offsets/delete-offsets，补齐 API 89 v0/v1、task assignment、offset lag、内部 topic 与 topology description | 210 个单元测试、15 个 CLI 测试；CI `30859766154` 六个 job 全绿，Kafka 4.3.1 实际验证 API 89 版本边界、Kafka 3.6.2 回归通过；真实 Streams 应用闭环待补 |
| 2026-08-04 | Streams reset/delete 二次审计 | 缺失 group 按原版视为 inactive 并继续 reset；空 inactive CSV 不再 panic；group 删除失败时不再误删内部 topic；内部 topic 错误进入结构化结果 | 211 个单元测试、15 个 CLI 测试；CI `30860540837` 六个 job 全绿，Kafka 4.3.1 验证缺失 group reset dry-run |
| 2026-08-04 | Streams Application Reset 入口 | 新增 `kafka streams-application-reset` 和兼容脚本；实现全部 reset 策略、offset 边界调整、active member/force LeaveGroup、内部 topic 精确推断与删除 | 215 个单元测试、16 个 CLI 测试；CI `30861552986` 六个 job 全绿，Kafka 3.6.2/4.3.1 实际请求及双 musl smoke test 通过 |
| 2026-08-04 | Console Share Consumer 入口 | 新增 `kafka share-consume` 和 `kafka-console-share-consumer.sh`；基于 KIP-932 实现 ShareFetch、显式 ACCEPT/RELEASE/REJECT、累计空闲 timeout、共享 formatter 与 delivery count | 219 个单元测试、17 个 CLI 测试；CI `30863139169` 六个 job 全绿，Kafka 4.3.1 实时消息与 ShareAcknowledge 闭环通过 |
| 2026-08-04 | Verifiable Share Consumer 入口 | 新增 `kafka verifiable-share-consumer` 和 `kafka-verifiable-share-consumer.sh`；对齐 JSON Lines systest 事件、verbose record、offset reset、三种模式与循环 accept/release/reject/renew pattern | 222 个单元测试、18 个 CLI 测试；CI `30863964909` 六个 job 全绿，Kafka 4.3.1 实际事件与 acknowledgement 闭环及双 musl smoke test 通过 |
| 2026-08-04 | Share Consumer Performance 入口 | 新增 `kafka share-consumer-perf-test` 和兼容脚本；实现多 consumer 并发、record/byte 计数、idle timeout、周期/逐 consumer/七列 CSV 汇总和 native connection metrics | 225 个单元测试、19 个 CLI 测试；CI `30865007900` 六个 job 全绿，Kafka 4.3.1 双 consumer 精确消费四条消息及双 musl smoke test 通过 |
| 2026-08-04 | Consumer Performance 入口 | 新增 `kafka consumer-perf-test` 和兼容脚本；基于 rdkafka/librdkafka 实现 topic/include、配置优先级、fetch/socket 参数、rebalance/fetch 时间及原版十列 CSV | 228 个单元测试、20 个 CLI 测试；CI `30867465950` 覆盖 Kafka 3.6.2 topic、Kafka 4.3.1 include/metrics、bundled glibc 与双 musl smoke test |
| 2026-08-04 | Producer Performance 入口 | 新增 `kafka producer-perf-test` 和兼容脚本；基于 rdkafka/librdkafka callback 实现三种 payload、Java 顺序随机源、key 分布、fractional throttle、warmup/steady-state、事务与延迟分位数 | 236 个单元测试、21 个 CLI 测试通过；Kafka 3.6.2 monotonic 与 Kafka 4.3.1 transactional 集成路径已加入 CI `30868691184`，CI 状态后续批量审计 |
| 2026-08-04 | End-to-End Latency 入口 | 新增 `kafka e2e-latency` 和兼容脚本；实现 named/legacy 参数、Java Random、自动建 topic、显式 high watermark、逐条同步 delivery→consume 及 key/value/ordered/null header 校验 | 241 个单元测试、22 个 CLI 测试通过；Kafka 3.6.2/4.3.1 往返路径已加入 CI `30869292636`，CI 状态后续批量审计 |
| 2026-08-04 | Verifiable Producer 入口 | 新增 `kafka verifiable-producer` 和兼容脚本；基于 rdkafka/librdkafka 实现异步 delivery、限速、acks、重复 key、value prefix、create time 与 systest JSON Lines 事件 | 245 个单元测试、23 个 CLI 测试通过；Kafka 3.6.2/4.3.1 集成路径已加入 workflow，按策略不等待 CI，状态后续批量审计 |
| 2026-08-04 | Verifiable Consumer 入口 | 新增 `kafka verifiable-consumer` 和 `kafka-verifiable-consumer.sh`；实现 classic/KIP-848 protocol、assignment/revocation、records/commits、verbose record_data、close-timeout 与废弃 `--consumer.config` | 提交 `ddba17a`；Kafka 3.6.2/4.3.1 集成覆盖有限消息与 verbose 事件链；按策略不等待 CI |
| 2026-08-05 | Replica Verification 入口 | 新增 `kafka replica-verification` 和 `kafka-replica-verification.sh`；按 broker Fetch（`replica_id=-2`）比较 record batch offset/CRC，输出启动行与 max lag 摘要；兼容 `--broker-list` 改写 | 253 个 library tests、25 个 CLI tests、Clippy/fmt 通过；Kafka 3.6.2/4.3.1 集成覆盖启动与 lag 报告；按策略不等待 CI |
| 2026-08-05 | Dump Log 入口 | 新增 `kafka dump-log` 与兼容脚本；实现 `.log` batch/record、StringDecoder、`.index`/`.timeindex` 基础 dump；专用 decoder 明确 unsupported | library/CLI 单测覆盖；Clippy/fmt 通过 |
| 2026-08-05 | Storage 入口 | 新增 `kafka storage` 与兼容脚本；实现 random-uuid、info、format(meta.properties)；bootstrap.checkpoint/SCRAM 边界标明 | format/info 单测闭环；Clippy/fmt 通过 |
| 2026-08-05 | 范围外入口清单 | 明确 11 个脚本不在复刻范围：Connect×5、server-start/stop、run-class、jmx、trogdor、完整 metadata-shell | 写入 §3.2 与结论摘要 |
| 2026-08-05 | Storage format 深度 | controller metadata 目录写入 `bootstrap.checkpoint`（partial-native-bootstrap-v1）与 `__cluster_metadata-0/`；标明 RecordsSnapshotWriter residual | format 单测断言 on-disk 产物；broker-only 不写 checkpoint |
| 2026-08-05 | bootstrap.checkpoint 安全修复 | **禁止** JSON 占用 Kafka 保留二进制名 `bootstrap.checkpoint`；改为 `kafka-cli-bootstrap.residual.json` + `__cluster_metadata-0/`；拒绝已有文本 checkpoint；dump-log 诊断文本 residual | 单测断言不写保留名、拒绝文本 checkpoint、dump 诊断路径 |
| 2026-08-05 | `--bootstrap-controller` 路由 | features/metadata-quorum/configs/cluster/reassign 去掉预置 Unsupported；将 controller 地址作为 admin bootstrap 目标；与 `--bootstrap-server` 运行时互斥 | 单元/CLI 测试覆盖解析、互斥、无旧桩消息；真实 binary 对不可达地址走客户端错误路径 |
| 2026-08-05 | Dump-log 伴生文件 | `.txnindex` AbortedTxn v0 与 producer `.snapshot` ProducerSnapshot v1 完整 dump | 单测合成文件驱动 shipped 解析路径 |
| 2026-08-05 | Dump-log 控制记录 | 解析 ControlRecordType：ABORT/COMMIT endTxnMarker、LeaderChange leaderId、Snapshot/KRaft 命名前缀 | library 单测 + offline_tools 真实 binary |
| 2026-08-05 | 部分支持评级收敛 | 将 groups/configs/features/offsets/cluster/reassign/metadata-quorum/e2e/verifiable-producer/consumer 升为「已支持」（核心动作齐全；Java 插件/metrics 等仍为有意差异） | 仪表盘 22 已支持 / 11 部分支持 |
| 2026-08-05 | 集成测试扩充 | 新增 `tests/offline_tools.rs`（7）与 `tests/kafka_4_depth_integration.rs`（11 ignored Docker 聚焦套件） | 普通 312；Kafka 4 单体 + depth 11 本地 `--features bundled` 全绿 |
| 2026-08-05 | 集成 fixture 加固 | 单节点 transaction/share coordinator RF=1；depth Share 预热 classic group + ShareConsumer 重试 | 修复本地 producer-perf 事务超时与 share FindCoordinator 竞态 |
| 2026-08-05 | e2e-latency 收尾 commit | 最终 Sync commit 对 NotCoordinator/CoordinatorNotAvailable 降级忽略（测量已完成） | 修复 Kafka 3.6.2 单节点集成 e2e 误失败 |
| 2026-08-05 | 本地全量集成 | offline 7 + Kafka 4 单体 + depth 11 + Kafka 3.6.2 单体，均 `--features bundled` | 本机全绿；Kafka 3 使用 `.kafka/kafka_2.13-3.6.2` |
| 2026-08-05 | 完整 testcontainers 套件 | 新增 `tests/kafka_full_integration.rs`：33 入口清单守卫 + offline dump-log/storage + 6 个 live 域矩阵（data-plane / groups / share / configs+ACL / admin / perf） | 普通 393；live 6 全绿（`--features bundled -- --ignored --test-threads=1`，约 2 分钟） |
| 2026-08-06 | 审计修复与回归测试 | storage residual 改为 `serde_json` 安全序列化；ISO-8601 `P`/`PT` 空时长拒绝并在 reset 规划前校验；topic-id 要求可解码 UUID；partition 负边界拒绝；CLI/offline/full live 回归 | 普通 400；`kafka_full_integration` live 6 全绿 |
| 2026-08-06 | 发布 v0.1.1 | 版本号 0.1.0 → 0.1.1；纳入完整 testcontainers 矩阵、审计修复与扩展测试 | 本地 fmt/clippy/400 普通测试 + full/mono live 全绿后打 tag |

## 12. librdkafka 2.12 能力闭环审计

此节仅是公开C Admin operation调用库存，不能作为全动作/参数/版本通过率。
22个枚举中旧AlterConfigs由IncrementalAlterConfigs替代，其余21项有实际CLI调用路径：
CreateTopics/DeleteTopics/CreatePartitions、DescribeConfigs/IncrementalAlterConfigs、
DeleteRecords/DeleteGroups/DeleteConsumerGroupOffsets、CreateAcls/DescribeAcls/DeleteAcls、
ListConsumerGroups/DescribeConsumerGroups、ListConsumerGroupOffsets/AlterConsumerGroupOffsets、
DescribeUserScramCredentials/AlterUserScramCredentials、DescribeTopics/DescribeCluster、
ListOffsets/ElectLeaders。

C API未暴露的功能不算永久缺口：当前已用Rust协议补齐controller bootstrap、
新ACL枚举/错误校验、reassignment、log dirs、quota/default config、
features/quorum/transactions/token、Share/Streams和显式API75分页等。
普通topics仍librdkafka；显式limit才走API75。storage/dump-log是原生磁盘格式实现，
并非依赖C客户端能力。不同路径共享认证/协商/错误处理，但全部组合仍须分别验收；
Java插件/sensors与服务端endpoint限制不能通过库存数字消除。
