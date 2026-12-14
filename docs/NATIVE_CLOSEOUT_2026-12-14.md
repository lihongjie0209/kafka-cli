# 原生能力本地收尾检查点（2026-12-14）

指定范围的本地功能验收已完成；**远程 CI、musl/ARM 实际运行及发行仍未完成**。
本记录不把忽略测试、配置接线、编译成功或旧版本发行结果计作运行通过。

## 已关闭的剩余功能验收

- OAuth：双构建各 216 正向 / 136 负向及 6 Java retriever oracle；独立
  5 秒 session 的刷新、真实投递、官方 validator 接受新 token、过期拒绝、
  关闭停止 HTTP 与恢复均通过。保留 1 秒 session 新旧二进制失败对照及原因。
  该冻结矩阵未启用 native-gssapi，不能冒充 GSS-enabled 全矩阵。
- GSS 续期：真实 KDC 初次及同 Session 延寿、源 FILE 临时不可见仍从 owned
  generation 续期、旧 lease 持有及源 hash 不变通过；KDC 拒绝、不可续期、
  过期拒绝均有真实证据。旧 OS 时间谓词失败没有改写成成功。
- 慢 KDC：完整 TCP 请求被 gate 保留时，调用方分别在 1500ms deadline、5ms
  cancel 返回；放行后迟到任务完成、排队取消项没有取票，同 worker 可恢复并退出。
  这不表示 MIT 的阻塞 C 调用可强制中断，也不表示网络超时必然零副作用。
- Windows JISAutoDetect：实际宿主 Windows JDK21.0.4+7 / Kafka4.4 的 382 条
  事实与 Linux 上相同 Rust 算法及现有表一致；不是 Windows Rust 二进制验收，
  不泛化为与 Linux JDK21.0.11 全量数据等价。

独立证据：
[OAuth](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md)、
[GSS/KDC](../tests/fixtures/GSSAPI_KDC_NATIVE.md)、
[Windows charset](../tests/fixtures/windows-jis/README.md)。

## 最终本地检查边界

| 检查 | 实际结果 |
| --- | --- |
| Rust1.96 default `cargo test --locked --tests` | 63 个 target，651 passed / 0 failed / 76 ignored；日志 `/tmp/kafka-closeout-final-default-tests.log` |
| Rust1.96 default all-targets Clippy `-D warnings` | 通过；日志 `/tmp/kafka-closeout-final-clippy.log` |
| fmt / diff whitespace | 通过 |
| GSS Python selection/runner 与交付配置测试 | 14 + 5 项通过；纯脚本测试，不是跨架构运行 |
| Rust1.88 `native-gssapi` check | 通过，Cargo 3.74s |
| Rust1.88 `bundled,native-gssapi` check | 通过，受控 C 更新约 39.93s；没有 MIT/OpenSSL 冷重建 |

Rust1.88 检查 source 为 `9618a40b535c9130745db16098198736387cafa2`，
其 Cargo.toml/Cargo.lock/build.rs/src/vendor/examples 与收尾提交的产品树相同。
两份实际 C archive 均启用 WITH_SASL_CYRUS 并定义当前 provider；bundled 的旧
archive 已更新，不能拿此前未含 GSS glue 的旧 archive 代验。
default / bundled（不含 native-gssapi）没有本次最终独立 Rust1.88 check，
已加入远程四组合 MSRV CI；不以 metadata 推断替代编译。

许可证只读闭包：211 个 normal/build Cargo 依赖、470 份许可源文本，
missing=0、escape=0；MIT/Cyrus/SIPB、公钥/签名、七个本地 patch 路径及 required
源码清单均已核对。dev-only 依赖没有伪装成产品许可闭包。
源码归档须绑定明确 revision，并由独立 proof 记录 hash；本地不运行会触发
冷 release 构建的 verify-source，也不把已有 debug 二进制称为新 release。

## 仍需要远程执行和单独授权

CI 已接 GNU 真 KDC、x86_64/ARM musl 真登录/FILE/续期/slow-KDC、四组合 MSRV，
但尚未推送本轮提交或得到这些远程结果。ARM 使用 literal argv runner，
host Java/KDC 工具不经 QEMU；本地只验 runner 参数，不冒充 QEMU 运行。

本轮没有推送 master、打 tag、发布新版本或进行本地 musl 构建。
要完成远程收尾，需要用户授权推送独立验收分支并运行 CI；发布仍是另一项操作。
