# 原生能力开发当前状态（2026-12-12）

本轮尚未全部完成。本文是持续开发检查点，不是发行验收或全功能完成声明。
实施清单与逐项标准见 [NATIVE_COMPLETION_PLAN.zh-CN.md](NATIVE_COMPLETION_PLAN.zh-CN.md)。
旧报告的“范围外/本轮完成”、33入口、旧测试总数不能用于描述当前开发树。
已发布 v0.2.1 与当前开发树也不是同一版本；本轮没有发布新版本。

## 仍须完成

| 队列 | 当前进度 | 结束条件 |
| --- | --- | --- |
| N04 OAuth/GSSAPI | 双SDK原生刷新/凭据接口开发中；curl0.4.50实际MSRV1.88检查通过 | 真服务登录、刷新、错误、双client隔离/释放，禁止外部kinit或Java运行时替代 |
| N06 全JDK charset | 173 canonical均已有原生decoder；`ebc28cc`状态编码6515870及`e337e73` Auto526116实际差分通过；有界Result/资产校验收口未完成 | 有效/畸形/别名与状态转换实际差分、无静默fallback，资产校验失败返回错误 |
| N09 实验版本opt-in | 4.4生产31..33已完成；官方实际支持配置启用metadata34（4.5-IV0） | 原生显式opt-in、默认仍拒绝、官方reader/真启动，不把实验版本宣称生产稳定 |
| N14 有限故障/授权 | A–D已交付：`b145f74`/`490cf24`/`d98f66c`，真实混合权限、coordinator切换、KIP848 epoch与68记录提交 | 指定4.4有限场景通过，不外推任意版本/权限组合；普通mutation timeout结果可能unknown |
| N17 server-stop | `a18712c`已交付，最终owned真实broker三次停止21.05s通过，4unit/alltargets strict通过 | 预览/筛选/信号/空PATH、PID身份防护与旧内核边界；绝不对其他fixture发信号 |
| N18 Trogdor客户端 | 模块`f660327`及CLI接线`0951bd1`已合，待编译/真实验收；不以接线算通过 | 真Agent/Coordinator NoOp任务生命周期/错误/清理；工作进程及任意Java workload执行不伪称原生 |
| 安全回归 | `0509309`已修JAAS及大小写敏感属性错误泄漏；独立CLI/SDK和清理测试通过 | 根树后续门禁继续；公开getter显式取值语义保留，不解析任意Java LoginModule |

## 已新增且有指定场景证据

- JKS多alias、PKCS12/JCEKS、inline/encrypted PEM、Ed25519/Ed448/RSA-PSS/DSA
  已有真实四路径/双构建或专项证据，见 [KEYSTORE_FORMATS.md](../tests/fixtures/kafka-jks/KEYSTORE_FORMATS.md)
  与 [NATIVE_KEY_ALGORITHMS.md](../tests/fixtures/kafka-jks/NATIVE_KEY_ALGORITHMS.md)。
- Java UTF16正则及raw headers：9677实际Java/Kafka reader差分，动态topic订阅真broker验证。
- locale/历法/历史时区：24712扩展及33280 US差分，classic/Share真实性能命令输出；
  固定JDK数据版本，不泛化未来CLDR/tzdb或用户自定义provider。
- 原生metadata-shell，包括history/man/POSIX编辑/补全、只读验证及default quota可查询扩展。
- Connect internal-topics创建/授权读回，以及明确metadata-only的plugin-path元数据操作。
- 原生JMX发现、batch/allattrs/OpenData、认证/TLS/mTLS、持续轮询/DGC/SIGINT清理；
  双JDK17/21 Ed448/DSA实际serverAuth+SAN查询已另行验收。
- 内置console formatter：现代协调器1120、旧版726、MirrorMaker380、remote2598官方差分；
  实际消费/提交/Share ack不重放，见 [CONSOLE_FORMATTERS.md](../tests/fixtures/CONSOLE_FORMATTERS.md)。

`3526edd`检查点本地459库测试通过、8明确忽略，20项decoder/offline集成通过，
bundled all-targets严格Clippy通过；这不是后续所有合并提交的最终总数，忽略项不算通过。
CI接线与远程实际通过分别记录；未本地构建musl，未证明真实ARM全功能矩阵。

## 真正需要单列的差异

任意第三方Java类加载/构造器/动态provider和JVM内部sensors不在原生进程中存在；
这不意味着其可用公开协议或Rust/C实现的功能可以一并划为“不可能”。
完整Kafka broker、Connect/MirrorMaker Java工作进程及通用run-class启动器不是原生客户端复刻。
plugin-path静态候选不冒充运行时loadability/version；Java仅用于独立测试oracle。
服务端不支持的API/endpoint、权限拒绝、实验开关和客户端缺口必须分别说明。

兼容入口已验收增加metadata-shell、JMX、Connect两辅助工具和server-stop；第39个Trogdor入口已接线待验。
入口数不是功能完成率。原报告§11历史记录保留，不将过去的范围决策当成当前永久边界。
