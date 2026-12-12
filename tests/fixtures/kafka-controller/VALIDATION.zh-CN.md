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
- controller listener 的 TLS/SASL fixture、leader 故障切换重试、真实旧 Kafka 版本矩阵、unregister/cancel 的真实变更尚未验收；不标完成。
- 没有改 `src/config.rs`、vendor、全局 CI 或全局开发计划/总报告。与 auth Agent 协调后仅新增直接 `ring=0.17` 依赖；Cargo.lock 仅本包依赖数组增加一行。
