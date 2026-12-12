# 原生能力最后一轮交付队列

基准：`9574a6d`。所有任务完成或形成有证据的明确限制之后才收口；
SDK缺少接口不是放弃理由。运行时不得新增Java/Python依赖，musl只在CI构建。

| 队列 | 负责人 | 交付与验收 |
|---|---|---|
| 日期残差 | dev-auth | 原生week/year/day等字段；Java边界差分；locale确定行为和无法覆盖的历法明确拒绝，不伪造等价 |
| Group状态闭环 | dev-controller | all-groups活跃Streams过滤；Share reset/delete-offsets真实offset与消费读回、active与非法输入无副作用 |
| dump-log残差 | dev-offline | 修正五类decoder帮助并测试；Share记录版本官方矩阵；审计并补常用可原生decoder |
| unclean选主 | master | 真RF2 stale replica、无可用ISR，原生unclean选主后leader/数据边界读回，明确数据丢失风险 |
| tiered offsets | master后续 | 建立实际offload fixture，验证本地/远端水位；外部存储插件仅broker测试资产，不进入CLI运行时 |
| 其他确定行为 | master | api-versions不存在broker的明确选择契约和负向测试；不能空成功掩盖选择错误 |
| 收口 | master | 全量普通测试、专项验收、Clippy/fmt；更新矩阵；批量CI接线与原生归档检查 |

验收不接受仅解析参数、仅codec或空列表成功。mutation需要读回真实状态；
故障fixture仅操作专属资源并验证清理。已有v0.1.2不冒充本轮交付。
JVM类加载/内部sensors、服务端未提供API和既定范围外入口分别记录，不计成可实现队列。
