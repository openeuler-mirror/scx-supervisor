<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# scx_hub 设计与包格式

## 1. 当前实现状态

当前仓库已经实现：

- 策略二进制和源码归档生成；
- SHA256生成；
- Manifest v1 JSON Schema及生成器；
- 平台、内核配置和 BPF kfunc兼容信息；
- Supervisor控制协议中的 `reload`、`start`、`switch` 和 `status`。

当前尚未实现：

- `scx_hub` 可执行程序；
- Hub上传服务和远程仓库索引；
- `verify`、`install`、`remove` 等安装命令；
- 发布者认证、签名和远程下载。

因此当前只能制作“待上传集合”，不能真正上传或通过 Hub安装策略。以下内容是
后续 MVP实现规范。

## 2. Hub职责边界

`scx_hub` 是策略包客户端和安装器，不是调度器 Supervisor：

- Hub负责校验、安装、注册、升级和删除策略包。
- `scx-supervisord` 负责进程生命周期、故障恢复和策略切换。
- 策略契约规定策略二进制如何运行。
- Manifest规定包元数据、兼容性和产物完整性。

Hub只消费自包含发布产物，不解析 Cargo依赖、不从源码构建策略，也不启动第二
个 scheduler loader。

## 3. 上传集合与 Manifest

```text
<name>-<version>.manifest.json
<name>-<version>-<architecture>.tar.gz
<name>-<version>-source.tar.gz
<name>-<version>.sha256
```

Manifest位于归档之外，用于同时记录二进制和源码归档的大小及 SHA256。v1必须
记录：

- 包名称、版本、描述和 SPDX许可证；
- 策略二进制、默认配置、就绪模式和策略契约版本；
- 最低 Supervisor版本、OS和体系结构；
- 必需内核配置、BTF和 sched_ext要求；
- 每个 BPF kfunc的精确返回类型和参数；
- scx版本、tag、commit、Adapter版本及构建工具版本；
- 二进制和源码产物的文件名、大小和 SHA256。

Manifest不使用最低内核发行版本推断兼容性。发行版回移补丁和 sched_ext接口
变化使版本号不足以代表能力。

来源类型：

- `native`：直接实现策略契约；
- `upstream-scx`：通过版本化 Adapter接入官方策略；
- `external`：其他独立维护的实现。

## 4. 安装前校验

MVP必须在写入任何系统文件前完成：

1. JSON Schema校验。
2. 包名、版本和文件名安全检查。
3. 恰好存在一个二进制产物和一个源码产物。
4. 文件大小和 SHA256校验。
5. tar路径、链接、设备节点和目录穿越检查。
6. 策略契约及最低 Supervisor版本检查。
7. OS和体系结构检查。
8. 必需内核配置检查。
9. BTF存在性及每个 kfunc完整原型检查。
10. `upstream-scx` 的仓库、不可变 tag和 Adapter身份检查。

`--force` 可以跳过非安全兼容性限制，但不能绕过完整性和归档安全校验。

## 5. 安装布局与事务

| 用途 | 默认路径 |
|---|---|
| Supervisor配置 | `/etc/scx-supervisor/scx-supervisor.toml` |
| 策略二进制 | `/usr/libexec/scx-supervisor/policies/<name>/<version>/` |
| 活动配置 | `/etc/scx-supervisor/policies/<name>.toml` |
| 源码归档 | `/usr/src/scx-supervisor/policies/<name>/<version>/` |
| 安装记录 | `/var/lib/scx-hub/installed/<name>/<version>.json` |
| 包缓存 | `/var/cache/scx-hub/packages/` |

安装流程：

1. 校验输入和兼容性。
2. 在目标文件系统临时目录解压并检查。
3. 将文件原子移动到版本化路径。
4. 缓存 Manifest和源码归档。
5. 备份并原子更新 Supervisor TOML。
6. 写入安装记录。
7. 通过控制协议调用 `reload`。
8. 仅在显式指定时执行 `start`、`switch` 或设置默认策略。

安装记录是卸载文件的唯一依据，Hub不得删除记录之外的用户文件。

## 6. Supervisor注册

```toml
[policies.scx_simple]
binary = "/usr/libexec/scx-supervisor/policies/scx_simple/0.2.0/scx_simple"
args = []
config = "/etc/scx-supervisor/policies/scx_simple.toml"
readiness = "status-file"
startup_timeout_ms = 5000
stop_timeout_ms = 5000
```

安装时保留无关配置，只替换同名策略条目。写入后调用 `reload`；失败时保留备份
及安装状态，供 repair或 remove恢复。

## 7. 计划中的 CLI

```text
scx_hub verify <upload-set-dir>
scx_hub install <upload-set-dir> [--replace] [--replace-config] [--set-default] [--start] [--switch] [--force]
scx_hub list
scx_hub remove <name> [--version <version>] [--remove-config]
scx_hub status
```

- 同名同版本默认拒绝，`--replace` 后重新执行完整校验。
- 同名不同版本并排安装，注册项指向新版本，旧版本保留到显式删除。
- 不自动覆盖用户修改的配置；`--replace-config` 必须先创建备份。
- 正在运行的策略不能删除，必须先停止或切换。

## 8. 信任模型与后续阶段

SHA256只能检测损坏，不能认证发布者。MVP由本地管理员决定信任哪些包，并对
所有归档执行防御性解压。

后续阶段再增加远程索引、下载缓存、分离签名、可信发布者、包撤回、配置迁移、
动态库依赖、策略 preflight以及 Supervisor drop-in配置。

社区策略当前继续贡献到本仓库 `policies/`。将来拆分独立策略仓库时，保持策略
契约和 Manifest兼容即可，不需要改变已发布策略的运行接口。
