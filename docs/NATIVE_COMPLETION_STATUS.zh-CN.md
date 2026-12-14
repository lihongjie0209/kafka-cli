# 原生能力开发当前状态（2026-12-14）

本轮指定范围的本地功能验收已完成，正在收尾 MSRV、源码交付与远程跨架构运行证明。
本文不是远程 CI 全绿、发行验收或任意场景全功能完成声明。
2026-12-13 曾按用户要求停止并提交；2026-12-14 已按新指示恢复有限收尾。
历史停止记录保留在 [停止检查点](DEVELOPMENT_STOP_CHECKPOINT_2026-12-13.md)，不代表恢复后的当前运行结论。
实施清单与逐项标准见 [NATIVE_COMPLETION_PLAN.zh-CN.md](NATIVE_COMPLETION_PLAN.zh-CN.md)。
旧报告的“范围外/本轮完成”、33入口、旧测试总数不能用于描述当前开发树。
已发布 v0.2.1 与当前开发树也不是同一版本；本轮没有发布新版本。

## 重点队列检查点

| 队列 | 当前进度 | 结束条件 |
| --- | --- | --- |
| N04 OAuth/GSSAPI | OAuth assertions/JWT-bearer双构建各216正/136负及6 Java oracle完成；独立5秒session真实刷新/失效/恢复闭环双构建通过。GSS真实双路登录/生产消费、同进程client隔离、FILE及同Session续期、KDC拒绝/不可续期/过期、slow-KDC调用方deadline/cancel与迟到清理已通过 | OAuth证据构建未启native-gssapi，不能冒充GSS-enabled全矩阵。旧generation时钟谓词失败保留，新MIT时间谓词下严格end增长及源FILE不变已实测；C阻塞调用不保证硬中断。跨架构运行CI已接，尚无远端通过声明。见[OAuth刷新](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md)、[GSS KDC](../tests/fixtures/GSSAPI_KDC_NATIVE.md) |
| N06 全JDK charset | 已交付：173 canonical、有界Result、完整12153381差分和973名称；真实broker14正向字节一致，3负向明确区别Java wrapper错误后raw fallback；新增Windows实际JDK/Kafka 382条Auto事实已由Linux Rust同算法对照通过 | 完整表基于Linux JDK21.0.11；Windows JDK21.0.4+7为有限分支事实，非Windows Rust binary运行验收。坏资产返回错误，未知编码原生明确拒绝，不照搬Java wrapper错误成功 |
| N09 实验版本opt-in | 已交付`73350e0`：显式unstable=true支持metadata34=4.5-IV0、16组官方reader差分、真实broker及五节点quorum | true无selector默认34；false保守默认/生产guard保留，实验版本不称生产稳定，公开enum存在不等于StorageTool支持 |
| N14 有限故障/授权 | A–D已交付：`b145f74`/`490cf24`/`d98f66c`，真实混合权限、coordinator切换、KIP848 epoch与68记录提交 | 指定4.4有限场景通过，不外推任意版本/权限组合；普通mutation timeout结果可能unknown |
| N17 server-stop | `a18712c`已交付，最终owned真实broker三次停止21.05s通过，4unit/alltargets strict通过 | 预览/筛选/信号/空PATH、PID身份防护与旧内核边界；绝不对其他fixture发信号 |
| N18 Trogdor客户端 | 已交付`4338798`：正式wrapper21.31s，8 coordinator/6 agent动作、真实NoOp生命周期及11单测；空PATH/alias/preview均过 | 仅原生REST客户端。工作进程及任意Java workload执行不伪称原生；原Java workerId解析缺陷与native i64扩展写实 |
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

GSS主分支`b3c7f79`的实际C ABI所有权/过滤3项、OAuth SDK5项与JAAS安全2项
回归通过；`0a489b4`双路由已由同实例静态MIT缓存完成Rust1.88 feature check/build。
这些ABI/编译检查不替代真实KDC运行。后续已独立完成真实Cyrus与Rust协议最终broker确认、
FILE只读输入、旧generation持有及同进程两个NativeClient身份隔离。恢复后的有限续期与
slow-KDC取消/迟到清理亦已完成，跨架构运行证据仍单列待远程CI。
测试realm profile的短主机名补全问题已独立定位；产品不写环境变量，但MIT可读取
既有realm配置，不能宣称完全不读环境。

## 真正需要单列的差异

任意第三方Java类加载/构造器/动态provider和JVM内部sensors不在原生进程中存在；
这不意味着其可用公开协议或Rust/C实现的功能可以一并划为“不可能”。
完整Kafka broker、Connect/MirrorMaker Java工作进程及通用run-class启动器不是原生客户端复刻。
plugin-path静态候选不冒充运行时loadability/version；Java仅用于独立测试oracle。
服务端不支持的API/endpoint、权限拒绝、实验开关和客户端缺口必须分别说明。

兼容入口已验收增加metadata-shell、JMX、Connect两辅助工具、server-stop及第39个Trogdor客户端入口。
入口数不是功能完成率。原报告§11历史记录保留，不将过去的范围决策当成当前永久边界。
