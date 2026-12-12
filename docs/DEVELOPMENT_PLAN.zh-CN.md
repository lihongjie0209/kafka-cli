# 后续开发与交付验收计划

基线：v0.1.2。按下表顺序持续推进；每阶段提交实现、测试和兼容性报告。不得以参数解析、存在测试文件或 CI 已触发代替验收通过。

## 交付边界（用户确认）

- 用户运行时仅依赖本项目原生二进制；优先原生 Rust SDK 与 librdkafka，公开 Kafka wire protocol 和磁盘格式也在 Rust 二进制内实现。
- 不通过 Java/Python/其他外部语言程序承载运行功能。JVM、Python、Docker 等允许作为开发测试工具和官方差分 oracle；生成后的 schema/corpus 随代码或测试发布，用户无需运行生成器。
- 在此技术范围内可实现的能力继续完成；SDK 未暴露接口不是放弃理由。需要补协议/版本协商时显式实现并验证。
- 无法在该边界实现或服务端拒绝的能力，在兼容矩阵分别标明：服务端版本/endpoint限制、Java类加载/运行时语义、尚未实现、尚未验证、产品范围外。不得笼统标为“Kafka原生客户端做不到”。
- 发布资产仍包含可选别名安装脚本；所有实际命令功能由同一二进制提供，安装脚本不是运行依赖。

| 阶段 | 交付物 | 验收标准与证据 | 状态 |
|---|---|---|---|
| 1 可靠性交付 | depth CI、发布质量门、安装包验证、准确能力矩阵 | actionlint；解压三平台包并校验版本/33 个别名；发布依赖完整 CI；controller 不完整路径标为部分支持 | 实现完成，发布端运行待验证 |
| 2 多 broker 基础 | 三节点 KRaft fixture、掉队/恢复测试 | RF=3/ISR=3 → 停止 broker3 → ISR=2 且 under-replicated 命中 → 重启 → ISR=3 且过滤为空；失败输出日志并清理专属资源 | 本地真实三节点通过，清理成功 |
| 3 多 broker 管理 | reassignment、限流清理、leader election、replica verification 场景 | 实际迁移到目标副本集合；verify 后 topic/broker throttle 清除或按 preserve 保留；leader 在 ISR 内切换；损坏/落后副本能被检测 | 迁移、preserve/清理、preferred election 三节点实测通过；异常 replica verification 待开发 |
| 4 鉴权矩阵 | TLS、SASL/PLAIN、SCRAM-SHA-256/512 fixtures | Admin/produce/consume/必要协议 fallback 均成功；错误口令、CA、ACL 拒绝均非零退出且不泄漏秘密；token create/renew/expire 闭环 | 默认/bundled 两轮7正向+80负向与token闭环通过；已合并1434fe0并接入CI |
| 5 Controller 会话 | 独立 controller bootstrap、专用多 controller fixture | 纯 controller listener 查询成功；动态 voter add/remove 后成员实际改变；不依赖 broker Metadata 初始化；不支持的 broker 版本明确报错 | 待开发 |
| 6 Storage | 二进制 bootstrap checkpoint、feature/voter/SCRAM 引导记录 | 官方 Kafka 能从 Rust format 的目录启动；官方 reader 读取生成文件；静态/动态 quorum 与 SCRAM 登录均有闭环；失败不留下伪完整目录 | 待开发 |
| 7 Dump log | offsets/transaction/cluster/remote/share decoder、snapshot 版本 | 官方生成的正常/截断/压缩/控制记录 fixtures 差分比对字段；损坏文件明确失败且无 panic；未知版本报错 | 待开发 |
| 8 深度兼容 | ACL 资源边界、Share async completion、metrics/date/regex 差异 | 针对每个报告缺口提供真实语义测试；能实现则实现，否则明确永久差异和原因；Java 插件不伪装为原生支持 | 待开发 |
| 9 发布验收 | 更新报告、版本、变更日志和三平台安装包 | 普通测试、Clippy/fmt、Kafka3/4/depth/multi/auth/controller 全通过；tag/manifest 一致；SHA256；x86 musl/ARM musl 启动；旧 glibc 环境 smoke test | 待开发 |

## 执行约定

- 普通开发不等待每轮远程 CI；定期集中修复。正式发布必须核对全部质量门和实际 Release 资产。
- musl 仅在 CI 构建；ARM64 经 QEMU 启动，CentOS7 目标需另有实际旧环境 smoke test。
- 每项失败先区分实现缺陷与基础设施问题；无法执行的验收标记“未验证”，不得标记完成。
- 不扩展 Connect/Broker 启停/JMX/Trogdor/完整交互式 metadata shell 的既定范围。
- 持续推进其他不依赖阻塞的任务；需要新权限或不可获得的外部条件时明确报告。

## 已执行验收记录

并行工作区：`dev-auth` 负责鉴权与必要 transport 补丁；`dev-controller` 负责纯 controller 会话；`dev-offline` 负责 storage/dump-log；主分支负责多 broker、发布质量门、合并及交叉回归。由 HERDR 创建独立关联 Worktree，分支提交审查后才合入，工作状态不等于验收通过。

- 三节点 Kafka 4.3.1：RF=3 的 ISR 掉队/恢复与过滤通过，退出清理通过。
- 三节点 Kafka 4.3.1：RF=2 副本集合从 `[1,2]` 迁移到 `[2,3]` 通过。
- `verify --preserve-throttles` 保留 topic 限流配置；普通 verify 后 topic 与三个 broker 的限流配置清除，均通过。
- preferred election 后 leader 为目标副本集合第一项 broker2，ISR 保持 2，通过。
- RF=2 迁移后生产两条实际记录，从 earliest 执行 replica verification 并报告零 lag，通过；offset/CRC 人为不一致场景仍待验证。
- 发布新增 readelf INTERP/NEEDED 静态断言与 CentOS7 容器启动检查；仅配置完成，尚未宣称 CI 实测通过。
- 鉴权缺口已修复：最小 vendor krafka `with_tls` 接口保留用户 CA/client identity；默认 rdkafka 显式启用 ssl。冻结脚本 SHA256：`463a8348299109efaf7baa559f15ae78cabb576182842ae14fbc01862624192d`，两轮完整通过。mTLS/JKS/token-based SASL登录与旧Kafka鉴权矩阵尚未验证，不能扩张本轮结论。
