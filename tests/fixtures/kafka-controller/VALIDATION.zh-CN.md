# Controller 工作区验收记录

日期：2026-12-12；分支：`dev-controller`；环境：WSL、原生 x86_64 GNU/Linux、Kafka 4.3.1 Docker。

## 已通过

| 项目 | 实际证据 |
|---|---|
| 纯 controller listener 引导 | 四个 `process.roles=controller` 进程，启动 broker 前成功查询 quorum status/replication、cluster id/endpoints、features；controller 日志无 broker Metadata 请求 |
| 动态 voter | 查询实际成员 `[1,2,3]`；dry-run 不变；add4 后 `[1,2,3,4]`；remove4 后 `[1,2,3]` |
| follower 入口及指定节点 | 不同 controller 地址执行查询/变更；features `--node-id 3` 走 controller 端点 |
| features 变更 | `kraft.version=1` upgrade dry-run 通过真实 UpdateFeatures API 验证 |
| resource configs | 默认 broker config 写 `background.threads=11`，从另一个 controller 读回值 `11` |
| quota mutation | controller API49 成功写 `producer_byte_rate=1024`；API48 未公布，查询非零退出且明确 Unsupported；不宣称 quota 查询支持 |
| SCRAM-SHA-256 / SHA-512 | 各自通过 controller 创建，真实 broker SASL listener 认证成功，controller 删除后新连接认证失败 |
| 非法凭据 | 弱迭代次数、非法字段非零退出；捕获 stdout/stderr 中无生成的测试密码；单测还覆盖重复字段、超大/非法迭代次数、空密码和随机盐 |
| controller 发起 reassignment | broker5 上建立真实分区；通过 controller API45 execute；从 broker 查询实际 replicas/ISR 都变为 `[6]`；controller list 为空 |
| 无 Metadata fallback | 模拟旧 controller 只公布 DescribeCluster v0；只收到 ApiVersions，请求返回明确 Unsupported；没有后续 Metadata |
| codec | DescribeCluster 所有截断前缀返回 Result 错误；错误 endpoint、空节点、IPv6 地址和顶层协议错误通过单测 |
| 清理 | 最终脚本 exit 0；四 controller、两 broker 容器全部删除，`docker ps -a --filter name=kafka-cli-controller` 为空 |

执行证据（当前机器）：

- `/tmp/controller-fixture-final.log`：脚本第 343 行纯 controller/voter 通过，第 393 行真实迁移通过，第 430 行两种 SCRAM 闭环及负路径通过。
- `/tmp/controller-regression.log`：`cargo test --locked --features bundled --lib --test cli --test offline_tools`，344 + 48 + 13 项通过。
- `/tmp/controller-clippy-final.log`：`cargo clippy --locked --all-targets --all-features -- -D warnings`。
- `cargo fmt --all -- --check`、`git diff --check`、三个 shell 文件的 `bash -n` 均通过。

复现：`bash scripts/test-controller.sh /absolute/path/to/kafka`。详细协议动作矩阵见同目录 README。

## 未完成或协议边界

- API48 quota 查询未在 controller 上公布。API50 SCRAM 查询虽在 ApiVersions 中公布，但 Kafka 4.3.1 ControllerApis 实际以 error `-1` 拒绝；客户端保留真实协议错误。不能将它们记录为查询支持。
- `reassign generate/verify`、RF 变更检查、broker throttle 清理、replica log-dir 移动需要 broker 数据；controller 参数路径明确报出剩余缺口，没有尝试 broker Metadata 初始化。
- DescribeCluster 的 endpoint type 必须匹配 listener，不能靠 controller 请求 BROKER topology 获取 broker 地址。相关 KIP 链接见 README。
- 首轮未验收 controller listener TLS/SASL、leader 故障切换重试及 unregister/cancel；这些项目的后续实测见下节。真实旧 Kafka 版本矩阵仍未验收。
- 没有改 `src/config.rs`、vendor、全局 CI 或全局开发计划/总报告。与 auth Agent 协调后仅新增直接 `ring=0.17` 依赖；Cargo.lock 仅本包依赖数组增加一行。

## 合并 master 后的后续验收

2026-12-12，先以 `7d9cadb` 合并 master（包含主分支首轮 controller 提交 `9d00d6d`），再独立实现以下后续工作。
构建、测试、Clippy 全部使用独立 `/tmp/kafka-controller-followup-target`，GNU/Linux bundled 构建，未使用 musl。
最终二进制 `/tmp/kafka-controller-followup-final-bin` 的 SHA256：
`e2347f7e474c75ec01c0565298b9d78f521e2938cd0f7d3ec9821098a6b9dd40`。

| 后续项目 | 实际验收与结果 |
|---|---|
| controller TLS listener | 四个纯 controller 通过 SSL 完成 quorum/cluster/features/configs/reassign 请求；错误 CA 非零退出，无密码输出 |
| controller SASL listener | SASL_PLAINTEXT、SASL_SSL 各覆盖 PLAIN、SCRAM-SHA-256、SCRAM-SHA-512；查询、config 写入/读回均通过；错误口令及 TLS 错误 CA 非零退出，无秘密输出 |
| 认证/TLS 失败不重试 | 连接池内层 retry 明确设为 0；会话遇 Auth/配置/ACL/decode 错误不重试；网络 mock 分别拒绝 SASL 和 TLS，断言各仅一次 TCP 连接且错误不包含密码 |
| leader failover 重试 | 暂停实际 leader1；单个 CLI mutation 在 15 秒总预算内成功，由新 leader2 完成；恢复旧节点后读回 `background.threads=13`，日志记录 ALTERED 与真实配置 JSON；无 shell mutation 重试 |
| leader 错误识别 | 顶层 NOT_CONTROLLER 及 quorum 分区级 leader 错误通过结构化协议识别；mock 先返回 NOT_CONTROLLER，再返回成功，断言请求体字节一致、重新 DescribeCluster、未发送 Metadata |
| 总预算 | 每次尝试最多 2 秒、退避 100 ms；所有尝试共用原请求超时预算；250 ms 单测证明多次重试后按总预算超时，认证错误只调用一次 |
| cancel 真实变更 | 源分区在 broker5；停止 broker6，向 6 发起迁移；list 实际存在 `adding_replicas=[6]`；controller cancel 成功后 list 为空，真实 replicas/ISR 回到 `[5]`，保留 throttles |
| unregister 真实变更 | 含 fenced 的注册列表先确认 broker6 已 fenced；controller unregister 成功；同一列表从 `[5,6]` 变为 `[5]`，不是用普通列表隐藏 fenced 节点模拟移除 |
| 资源清理 | 最终两个脚本 exit 0；所有六个管理场景容器及安全矩阵容器删除；controller 名称过滤无容器，八个固定端口的 ss 查询为空 |

最终证据（当前机器）：

- `/tmp/controller-security-final.log`：7 个安全组合及 10 个错误口令/CA 负路径通过；最后输出 `Controller TLS/SASL listener matrix passed without broker processes.`。
- `/tmp/controller-followup-fixture-final.log`：第 366 行 leader1→2 与前面的真实配置 JSON，第 468 行 cancel，第 497 行 unregister（前面记录注册集合前后 JSON），第 534 行两种 SCRAM 创建/认证/删除及负路径；整个脚本 exit 0。
- `/tmp/controller-followup-regression.log`：350 个库测试、48 个 CLI 测试、13 个离线工具测试通过，共 411 项；其中包含 SASL/TLS 单连接计数、NOT_CONTROLLER 请求重放和总预算测试。
- `/tmp/controller-followup-clippy2.log`：`cargo clippy --locked --all-targets --all-features -- -D warnings` 通过。
- `/tmp/controller-followup-build-final.log`：最终本机 GNU bundled 二进制构建通过；fmt、diff 空白检查和 shell 语法检查通过。

固定端口：controller 使用 `19193,19293,19393,19493`，broker 使用 `19592,19593,19692,19693`。
安全矩阵仅使用四个 controller 端口；两套脚本顺序运行，结束即清理，不能并发运行。

后续提交未修改 `src/config.rs`、auth fixture/脚本、vendor、依赖清单/锁文件或全局 CI/开发计划/总报告。
`generate/verify` 等依赖 broker 数据的边界、API48 不支持及 API50 的真实协议拒绝保持原样；真实旧版本矩阵仍未完成，不伪称验收。
