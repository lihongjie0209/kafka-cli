# 原生替代能力补全计划（v0.2.1 后）

## 完成标准

本计划替代“既定队列完成即整体完成”的旧口径。成本高、SDK 缺接口、
暂未测试均不是排除理由。运行时只允许本项目二进制及 Rust/C 原生库；
Java、Python、keytool 仅用于独立测试 oracle，不得由产品调用代执行。
以仓库固定 Kafka 源码以及 3.6.2、4.3.1、4.4.0 发行包为明确兼容基线；
未来尚未存在的协议版本不作无限兼容承诺，未知输入必须明确拒绝。

## 实施队列

| ID | 必须完成的能力 | 验收要求 | 当前状态 |
|---|---|---|---|
| N01 | JKS 多私钥与显式 alias | Java 生成多身份库；选定身份真实 mTLS、无 alias 歧义拒绝、错误 alias 无秘密泄漏 | 已交付：`e22c2f5`，RSA/EC 四路径与28负向；格式化测试修复`bbd18e0` |
| N02 | PKCS12/JCEKS | 官方生成、正确/错误密码、信任/身份四路径互操作；格式/长度检查及秘密清理 | 已交付：`64458b7`/`5209f47`，双构建6/80及offline14/11；无共享crypto/legacy模块的hermetic运行通过 |
| N03 | inline/encrypted PEM 全路径 | librdkafka 与 Rust 协议同配置真实 TLS/mTLS；不写明文私钥临时文件 | 已交付：双构建PEM4/32与store6/80、离线14/11通过；JMX共享transport及None配置policy已接且真TLS/算法query通过 |
| N04 | OAuth/Kerberos 统一原生鉴权 | static/file token、client credentials、assertion文件/原生签名模板/JWT-bearer、HTTP(S)/mTLS及GSS keytab/ccache续期；双SDK真实正负与取消；不得运行Java/外部kinit | 本地有限验收完成：OAuth `fa92728`/`19a49ee`/`dba27ee` 双216正/136负、6 Java oracle及5秒session刷新闭环（native-gssapi关闭）；GSS双路登录/生产消费、FILE及同PID隔离，同Session严格延寿/拒绝/过期`dd48256`、slow-KDC deadline/cancel/迟到清理`9a1b12e`均通过。跨架构实际运行与最终交付仍待远程CI，不泛称全平台完成 |
| N05 | console 内置反序列化器 | 官方标量、UUID、字节/集合类型逐项；key/value/headers、配置覆盖、非法长度、null 差分 | 已实现：515实际Java差分与真实broker key/value/header当前树复跑通过；N16补齐file/CLI/property代际优先级真消费；编码扩展单列N06 |
| N06 | 非 UTF-8 编码 | Java Charset 基线逐项比对，BOM/畸形/替换语义及配置优先级；不冒称 WHATWG=Java | 173 canonical已交付：`02f165c`有界Result，完整12153381实际差分与973名称、16原生校验通过；`cc20b7a`真实broker14正/3差异负向通过。Linux JDK21.0.11完整事实；`0ecb0b3` Windows JDK21.0.4+7实际382条Auto事实/Linux同算法测试通过，非Windows Rust binary验收 |
| N07 | Java 正则语义 | 盘点各执行引擎，补原生兼容层；反向引用、断言、flags、错误诊断与官方差分 | 已交付：`930c06b`/`b6177aa`/`8a4b206`；9677实际Java/Kafka reader差分、vendor110单测5doc通过；真实动态订阅及deadline已验收 |
| N08 | locale/完整日期历法 | 显式 locale、周规则、历史历法/时区与 Java oracle；不得静默按 US 输出 | 已交付`3dbfc87`/`43016fa`：24,712 locale/历法差分+33,280 US/DST、2离线CLI、实际classic/Share perf选定locale输出通过；固定JDK21数据版本 |
| N09 | storage 4.4 | 生产 metadata31..33/feature defaults/deps、reader、真启动、controller 初始化；实验34单列 | 已交付：生产`5ac45e3`、实验opt-in `73350e0`；16组官方format/reader、真实34 broker及五节点初始化/加入/新多数派通过，false保守默认/guard保留，true无selector按官方选34 |
| N10 | 原生 metadata shell | metadata image/snapshot 加载、路径与交互命令，官方 shell 差分，无 JVM 运行依赖 | 已交付：`30e7095`/`f5f8713`，核心33官方命令，扩展18 tests/真实PTY14动作/termios恢复/default quota零写入验收通过 |
| N11 | Connect internal topics | 官方 create/worker-config、分区/RF/配置、存在与错误结果真实读回 | 已交付：`8b9fd19`证据，7模块单测/1.88 check、6段真实4.4状态/授权差分通过 |
| N12 | Connect plugin path 原生辅助 | 官方动作逐项分析；文件/JAR/manifest/class 元数据可原生处理的动作实现并验收 | metadata-only list/sync/providers已验收：`c4bfc40`，真实JAR/Java oracle三组通过；任意构造器/Versioned.version执行明确属JVM边界 |
| N13 | 原生 JMX 客户端 | JMX/RMI 发现/属性查询/认证及有界协议错误，真实 JVM 只作为被管理端/oracle | 已交付discovery/allattrs/OpenData/正式CLI持续轮询+DGC，短lease/慢getter/SIGINT清理通过；双JDK17/21 Ed448/DSA真实查询证据见最新JMX fixture |
| N14 | 故障/权限验证缺口 | coordinator/rebalance、混合错误、远端故障等按具体有限场景补测，不把已有路径称未实现 | A–D已验收：`b145f74`/`490cf24`/`d98f66c`，真实混合权限、coordinator重发现/总预算、KIP848 epoch及68记录提交；普通mutation timeout可能unknown，未扩任意权限/版本矩阵 |
| N15 | 更多内置TLS私钥算法/属性 | 不以先前RSA/EC白名单代替SDK实际能力；EdDSA/DSA/RSA-PSS及PKCS8属性逐项读入/握手或明确服务端安全策略 | 已交付：`f70d538`/`2509577`；双构建client21/20、Ed448及DSA server各4/8及普通鉴权回归通过；JMX另有双JDK实际query证据 |
| N16 | Kafka 内置 console formatter | NoOp/Logging、coordinator、MirrorMaker及remote metadata formatter 原生实现；官方输出/过滤/墓碑/错误策略及实际消费验证。任意第三方 JVM formatter 不包含在此有限集合 | 已交付`3526edd`：现代1120/旧版726/Mirror380/remote2598官方差分，真实CLI消费/提交/Share ack不重放71.89s通过；检查点459库+20 offline通过、8ignored，alltargets strict通过 |
| N17 | 原生server-stop | Linux进程准确匹配、node/role筛选、SIGNAL、预览/执行、PID复用防护；仅对owned实际broker测试 | 已交付`a18712c`：4unit/alltargets strict、实际native/alias/official三次owned broker停止21.05s通过，无force；旧内核kill竞态明确披露 |
| N18 | Trogdor REST客户端 | client/agent-client各官方动作、JSON/表格、真实Agent/Coordinator读回及错误；不运行Java helper | 已交付`4338798`证据：正式wrapper21.31s、全部8/6动作、11 unit/1.88/strict及空PATH/alias通过。agent/coordinator工作进程及任意Java TaskSpec执行仍为运行时边界 |

每项交付必须包含：产品执行路径、正常/错误单元测试、独立互操作或真实集成证据、
兼容矩阵更新。解析成功、空列表、dry-run、退出码0或 CI 文件存在均不构成完整验收。
保持 Rust1.88；musl 在 CI 构建，不在本地构建；本轮不自动发布新版本。

## 允许排除的条件

仅允许基于具体动作的证据排除：必须执行任意第三方 JVM 字节码、读取本进程
不存在的 JVM 内部状态，或 Kafka 服务端没有/明确拒绝所需 API。
Connect/Broker/MirrorMaker/Trogdor 的原版 JVM 运行时、通用 run-class、任意 JAR
插件执行及 Java 内部 sensors 不伪装成原生等价物；其原生可实现的管理/离线辅助
动作仍需逐项完成，不能整体用“独立产品”排除。

## 状态纪律

未完成项持续保留在本表；实现与运行验收分别记录。每个子队列结束后应主动
汇报并继续后续项。最终只有本表可实现项均验收或出现有证据的真实边界，
才能宣告用户要求完成；版本发布和旧队列完结不等于整体完成。
