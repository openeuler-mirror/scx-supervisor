<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# 策略与开发者指南

## 1. 策略包原则

一个策略目录必须是可独立复制、构建和发布的完整 Cargo workspace，至少包含：

```text
policies/<name>/
├── .cargo/config.toml
├── Cargo.toml
├── Cargo.lock
├── compatibility.toml
├── README.md
├── <default-config>.toml
└── src/
```

策略不得依赖 `../../crates` 或仓库根目录。推荐直接使用 registry精确版本：

```toml
[dependencies]
scx_utils = "=1.0.21"
libbpf-rs = "=0.26.0-beta.1"

[build-dependencies]
scx_cargo = "=1.0.21"
```

只有官方 crate不包含所需文件、需要离线源码基线或存在本地补丁时，才在策略
目录保留最小 `third_party/scx` 快照。无论采用哪种方式，都必须提交策略自己的
`Cargo.lock`。当前 `scx-simple` 使用本地快照作为旧 ABI参考实现。

## 2. 创建策略

从最小进程模板开始：

```bash
tools/new_policy.sh scx-my-policy
```

从可编译的 BPF参考策略开始：

```bash
tools/new_policy.sh scx-my-policy scx-simple
```

随后修改包名、二进制名、默认配置、BPF加载和 detach逻辑，以及
`compatibility.toml`。

策略必须遵守[架构文档中的策略契约](ARCHITECTURE.md#4-策略契约-v1)：支持
`--config`、正确处理 `SIGTERM`、使用约定退出码，并在 BPF attach后报告
`ready`。

## 3. Policy Contract参考代码

Rust策略携带目录内的 `src/policy_contract.rs`，不依赖仓库内 SDK路径：

```rust
mod policy_contract;
use policy_contract::{StatusDocument, StatusReporter, StatusState};
```

检查参考代码快照：

```bash
tools/sync_policy_contract.sh --check
```

## 4. 内核与 BPF兼容性

兼容性按能力声明，不使用最低内核发行版本推断。`compatibility.toml` 必须记录：

- 必需和建议的内核配置；
- scx版本、tag、commit和来源；
- `libbpf-rs` 及最低 Rust版本；
- 使用的 struct_ops callback；
- 每个直接调用的 `scx_bpf_*` kfunc；
- 每个 kfunc的返回类型、有序参数名、参数类型和原型来源。

基本内核配置通常包括：

```text
CONFIG_BPF=y
CONFIG_BPF_SYSCALL=y
CONFIG_BPF_JIT=y
CONFIG_DEBUG_INFO_BTF=y
CONFIG_SCHED_CLASS_EXT=y
```

CO-RE可以适配结构体布局和字段偏移变化，但不能修复 kfunc删除、重命名或原型
变化，也不能消除 verifier和 struct_ops语义差异。

静态检查源码调用与 vendored头文件声明：

```bash
tools/check_policy.py policies/scx-my-policy
```

在目标机上检查内核 config和 BTF kfunc完整原型：

```bash
sudo tools/check_kernel_compat.py policies/scx-my-policy
```

## 5. 构建和运行

```bash
cargo build --locked --manifest-path policies/scx-my-policy/Cargo.toml

sudo policies/scx-my-policy/target/debug/scx_my_policy \
    --config policies/scx-my-policy/policy.toml
```

独立运行验证通过后，再注册到 Supervisor并测试：

```bash
sudo scx-policyctl list
sudo scx-policyctl start my-policy
sudo scx-policyctl status
sudo scx-policyctl restart
sudo scx-policyctl stop
```

## 6. 打包与发布

生成二进制归档、源码归档、Manifest和 SHA256：

```bash
packaging/scripts/package_policy.sh policies/scx-my-policy dist
(cd dist && sha256sum -c scx_my_policy-0.1.0.sha256)
```

普通源码包不包含 registry源码，离线构建要求本机 Cargo缓存中已有依赖。生成
可在空 Cargo缓存中构建的完整离线包：

```bash
packaging/scripts/package_policy.sh --vendor policies/scx-my-policy dist
```

`--vendor` 只在发布目录生成依赖源码，不应将 `vendor/` 提交回主仓库。

核心组件发布：

```bash
cargo build --locked
cargo test --locked
packaging/scripts/package_source.sh 0.2.0 dist
```

发布前必须检查锁文件、独立构建、兼容声明、SPDX、第三方来源、归档内容和
SHA256。GPL策略二进制必须与对应源码归档和许可证文本一起分发。

## 7. 社区贡献

MVP阶段，社区原生策略和官方策略 Adapter均提交到本仓库 `policies/`。每个
策略保持独立 workspace，无需修改根 workspace。官方策略 Adapter还应包含
固定上游仓库、不可变 tag、构建参数和 Adapter版本的 `recipe.toml`。

完全独立编写的文件可以使用 `MulanPSL-2.0`。复制或派生自 sched-ext/Linux
的文件必须保留原 SPDX和版权声明。所有第三方导入都必须记录来源、版本、
本地修改和许可证。
