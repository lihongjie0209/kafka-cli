# 原生能力最后一轮交付队列

> 本文保留旧交付队列，并补本轮有限验收收口；N04与Windows charset不再列为本地未完成。
> 最新进度见 [NATIVE_COMPLETION_STATUS.zh-CN.md](NATIVE_COMPLETION_STATUS.zh-CN.md)。
> 远程GSS musl/ARM真实运行仍为T、待授权推送，最新source/MSRV归档进行中，不声称全绿或已发布。

## 本轮收口（2026-12-14）

| 队列 | 已交付证据 | 准确边界 |
|---|---|---|
| N04 OAuth | `fa92728`+`19a49ee`+`dba27ee`；[最终冻结](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md)default/bundled各216正/136负、六Java oracle；独立5秒session真实刷新/失效/关闭/恢复两构建均过 | 两构建native-gssapi均关闭；不冒充GSS-enabled矩阵，旧1秒session失败保留；非任意Java provider |
| N04 GSSAPI | [真实KDC](../tests/fixtures/GSSAPI_KDC_NATIVE.md)：full、FILE、同PID client隔离/生命周期、`dd48256`续期与`9a1b12e`slow-KDC均通过 | 本地有限场景闭环；阻塞C调用不承诺可强制中断，超时后不保证零KDC副作用；远程GSS musl/ARM实际运行仍T |
| N06 charset | [全173 canonical/有界资产](../tests/fixtures/JDK_CHARSETS.md)；[Windows事实](../tests/fixtures/windows-jis/README.md)`0ecb0b3`：Windows21.0.4+7/Kafka4.4的382条；父Linux同Auto算法另1 pass | Linux旧全量基线21.0.11与本次Windows版本分开；Windows Rust binary未验，不把有限样本扩成跨平台全量证明 |
| 当前本地检查点 | 父default650 passed/76 ignored；Windows定向另1 pass；Rust1.96 all-targets严格Clippy/fmt过 | 是检查点，非最终树全矩阵；不把ignored或不同构建结果相加 |
| 最新交付 | source/MSRV归档收口中 | 历史归档不代替最新树；远程CI/musl/ARM真实运行待授权推送，本次不构建、不发布 |

只读核对`src/cli.rs::compatibility_command`现有39个匹配项；原33入口详细矩阵与新增六项
独立证据见[能力审计](CAPABILITY_EVIDENCE_AUDIT.md)，名称数量不代表动作/参数完成率。

## 历史队列（2026-12-12）

历史基准：产品代码`a57cc57`，源码归档`39c281f`（2026-12-12）。当轮规划实现与本地验收已完成，
各项以固定提交的真实证据为准，不以CI配置或codec存在推断通过；
SDK缺接口不是放弃理由。运行时为Rust二进制，Java/Python及broker插件仅作测试资产，
musl只在CI构建。产品代码冻结后普通回归486 passed/0 failed/47 ignored（406 lib），v0.1.2仍是旧代码。

| 队列 | 当前状态 / 已合入提交 | 真实证据与保留范围 |
|---|---|---|
| 日期残差 | V（有界） `d2cda24`，开发`124611f` | [PERF_DATE_COMPAT](../tests/fixtures/PERF_DATE_COMPAT.md)：固定Locale.US、Sunday/minimum-one，Y/w/W/F/G/L，八时区33,280 Java差分/year10000；前1583含BCE/混合历法拒绝，前1900地域时区拒绝、固定UTC/GMT允许；不等于任意locale/全历法/所有tzdata |
| Group状态闭环 | V（4.3.1指定场景） `a6f51f3` / `937af00` | [all-groups](../tests/fixtures/STREAMS_RECOVERY.md)四类型实际同时活跃/13组精确集合差分；[Share offsets](../tests/fixtures/SHARE_GROUP_OFFSETS.md)四策略/reset与删除读回、active/非法输入零offset/topic副作用、ack后不重投/earliest重放/latest不重放；group删除/多topic部分结果不外推 |
| Kafka4.4 topology | V（有plugin的指定场景） `0c7aea0` | [完整图](../tests/fixtures/STREAMS_TOPOLOGY_V1.md)：官方archive SHA512核验、API89 v1实际11节点与原版/DSL全字段一致、停app仍可查/重启续处理；4.3仍Unsupported；InMemory plugin不证明broker重启/协调器failover持久 |
| Kafka4.4 Share扩展 | V（指定4.4场景） `f11ae47`，开发`e42b3e4` | [Share4.4](../tests/fixtures/SHARE_GROUP_OFFSETS_44.md)：六组追加目标/双向CSV roundtrip、真实Classic commit8→CSV→absent Share初始化，preview不创建/execute8/首次仅offset8；缺offset原生拒绝vsJava默认0/clamp差异保留；4.3不支持这些原版选项，coordinator/KIP848等仅留有限验证边界，不新增任务 |
| features独立映射/level变更 | V（有界） 产品`16953f0`，fixture`c9268a3`/`cac9506` | [独立验收](../tests/fixtures/FEATURES_CATALOG_AUDIT.md)：78双版本差分/8负例，12项真实safe/unsafe降级、升级、disable/恢复和Java finalized读回；metadata30→29拒绝不变，不承诺全部metadata可逆；storage guard未变 |
| dump-log残差 | V（有限corpus） G7 `93136ab`、Share `e215791`、内置decoder `883d490`/`695b143` | [offline矩阵](../tests/fixtures/README.offline.md)：94官方JAR+1单列source-derived、384检查/32 Share原版输出；[四内置类](../tests/fixtures/DUMP_BUILTIN_DECODERS.md)77两版官方cases、空PATH当前binary与真实help断言；未来版本/任意Java类不泛化，raw数组/显式null显示差异保留 |
| unclean选主 | V（指定故障序） 产品`0ed4ba5` / fixture`17acef6` | [unclean](../tests/fixtures/UNCLEAN_ELECTION.md)：真实RF2失ISR/leader=-1→显式leader2/ISR[2]、LEO2→1；full+exact通过，容器/网络/三端口释放；修non-null NO_ERROR误报Success；不等于全部权限/版本/故障组合 |
| tiered offsets | V（单broker/fs插件） `7232b93` | [tiered](../tests/fixtures/TIERED_OFFSETS.md)：160条真实上传、本地段驱逐、Rust record0 remote read、六spec与GetOffsetShell一致；不外推云插件鉴权/remote故障/多broker迁移 |
| 显式broker选择 | V（原生扩展契约） `a89a16e` | 真实broker1返回实际API、missing999明确拒绝，不再空成功；[同一多brokerfixture](../tests/fixtures/UNCLEAN_ELECTION.md)验证 |
| 原生统计残差 | V（实际SDK numeric快照） `ec01937` | [native指标](../tests/fixtures/PERF_NATIVE_AUDIT.md)：真实producer208/consumer314 numeric字段及各200条消息，保留native名称/原始单位/缺失与异步采样语义；字段数非固定契约，不伪造Java-only sensors |
| 历史交付收口 | 仅旧冻结树本地完成 | 486普通测试/406 lib通过、严格Clippy/fmt通过；[旧交付](NATIVE_DELIVERY_39c281f.md)实际Rust1.88 native check/debug、690源码文件与包内路径、33aliases和412许可项均过；不代替最新source/MSRV归档或远程运行 |

V只覆盖证据指定版本、状态和构建，T为实现或验收尚未闭环；两份详细矩阵见
[能力证据审计](CAPABILITY_EVIDENCE_AUDIT.md)与
[兼容报告](KAFKA_COMPATIBILITY_REPORT.zh-CN.md)。
父工作区checkpoint `a21000b`已有484 passed/0 failed/45 ignored（405 lib）及严格Clippy exit0；
该历史checkpoint早于`f11ae47`及features冻结；上述486/47同属旧冻结点，不是当前最终回归数。
CI4.4 job仅由`d248793`/`5afa59c`接线；checksum脚本四测试/实际4.4包SHA验证已本地通过，远程run未据此宣称。
不能把有限V相加成100%功能完成率，或将静态schema/空列表/exit0当mutation成功。
故障fixture只操作专属资源且检查清理；Java插件/内部sensors、服务端API限制和既定范围外入口分别记录。

已交付项不再以旧“不支持/残差JSON/同步async/仅协议”描述；
历史变更表仍保留其当时事实。最新OAuth/GSS/charset本地闭环以顶部冻结证据为准；
source/MSRV归档尚在收口，远程CI/musl/ARM实际运行仍T，任意版本/Java插件等价不属于已证明结论，不能以本地完成冒充全绿或已发布。
