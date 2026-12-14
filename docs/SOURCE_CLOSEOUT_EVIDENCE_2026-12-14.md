# 最终 source-only 归档证据（2026-12-14）

归档绑定父分支提交 `631cc2dc6d556b3f3027daefbcf78c7ca374d64c`，包含
[本地收尾报告](NATIVE_CLOSEOUT_2026-12-14.md)。离线工作树合并提交为
`a2e625336ce3afe1f318a9cca278b053110dcd95`；本证据文档在归档之后提交，
不属于该归档。没有产品修改、二进制归档、CLI 构建或发布。

## 生成与身份

使用现有脚本，显式指定父提交：

```sh
python3 scripts/package-native.py source --version 0.2.1 \
  --revision 631cc2dc6d556b3f3027daefbcf78c7ca374d64c \
  --output target/evidence/final-closeout/source.tar.gz \
  > target/evidence/final-closeout/source.json
```

- 文件：`target/evidence/final-closeout/source.tar.gz`，19,254,182 bytes。
- SHA256：`4c01c81c9c60bd4c1aff70ac8dad69111f947227cf05388227180a9270d3b0bd`。
- 同目录 `source.tar.gz.sha256` 与 `source.json` 均已核对归档摘要和 revision。
- 完整解包/许可核验记录：同目录 `source-proof.json`，SHA256
  `a04f0304ab2a4765e9471e474bfa0e843f7c5257d5d7d08aed1639cc5de12a53`。

这些文件保存在本机忽略的 `target/evidence/final-closeout/`，未纳入 Git。
该目录连同解包树、metadata、许可审计副本共 97,897,869 bytes，低于 1GiB 预算。

## 解包核验

- 逐一对照 `git ls-tree -rz` 的 **6160** 个 tracked blob：内容全部一致，
  没有缺失或额外归档文件。5812 个 `100644`、348 个 `100755` 文件的完整
  Unix permission bits 均一致；metadata 执行后再次核对内容和模式。
- 打包脚本的 **60** 项 REQUIRED 均非空并通过。七个 patch 路径
  `vendor/{krafka,rdkafka-sys,rdkafka,java-properties,java-regex,krb5-src,sasl2-sys}`
  均在解包树内；其 manifest、lib 与声明的 build 文件通过脚本检查。
- 在解包树执行 Rust1.88 的
  `cargo +1.88.0 metadata --locked --offline --format-version 1 --features bundled,native-gssapi`。
  根 manifest 加七个 patch manifest 均存在且位于该解包树内；没有引用原工作树的
  本地依赖路径。原始输出为同目录 `locked-metadata.json` 和 stderr 日志。

## 许可证闭包

使用归档内 `package-native.py` 的现有 `licenses` 校验逻辑，以 Rust1.88 offline
metadata 选择 `bundled,native-gssapi` 的 normal/build 闭包，包括 target-specific
边，不计仅 dev 依赖：**211** 个 Cargo 依赖、**470** 份许可文本，所有文本非空，
路径不越界，复制后逐份核对 SHA256。三个 reviewed override 为 crc32c 0.6.8、
r-efi 5.3.0、r-efi 6.0.0，其上游提交与冻结文本摘要通过脚本校验。

MIT Kerberos 1.22.3、Cyrus SASL 2.1.28 的独立组件清单通过；包含 MIT NOTICE、
GSS 许可、两份 SIPB copyright header、Cyrus COPYING/acknowledgement 与子组件
许可，以及构建支持代码的许可全文。schema、日期和 charset 数据的说明随原脚本
收集。维护者公钥、MIT 原始签名及 wrapper 升级说明均在已逐 blob 核对的归档内；
本次没有重新下载或声称重新执行签名验证。原验签与静态依赖证据见
[GSSAPI_STATIC_DEPS.md](../tests/fixtures/GSSAPI_STATIC_DEPS.md)。

许可审计 inventory 位于本机同目录
`license-audit/THIRD_PARTY_LICENSES/inventory.json`，SHA256 为
`81927cbbf8f415252a9a87ea2ed7f2f681682625fb4025f0203e5ab96bd71591`。
它是独立审计副本，不是额外注入 source.tar.gz 的文件。

## 验证范围

本次没有执行 `verify-source`、release build、本地 musl、独立源码构建或二进制运行。
metadata 成功仅证明依赖路径与锁定解析；不等价于从归档完成编译。
Rust1.88 两个交付 feature 的实际 check 仍引用收尾报告中的 `9618a40`：
该提交与归档 revision 的 Cargo.toml/Cargo.lock/build.rs/src/vendor/examples
差分为空。default 与 bundled（无 native-gssapi）没有本次最终独立 Rust1.88
复验，远程 CI 结果也未在此宣称通过。
