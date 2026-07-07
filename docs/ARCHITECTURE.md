<!-- SPDX-License-Identifier: MulanPSL-2.0 -->

# scx-supervisor 架构

## 1. 定位与边界

`scx-supervisor` 管理 sched_ext策略进程的启动、停止、切换、就绪确认和故障
恢复，但不直接加载 BPF，也不绑定特定 scx、libbpf或内核版本。

```text
scx-policyctl / scx_hub
          │ 控制协议 v1
          ▼
    scx-supervisord
          │ 策略契约 v1
          ▼
      策略进程
          │ 策略自行选择
          ▼
 scx_utils / libbpf / BPF
```

边界分为三层：

1. 控制面：客户端通过控制协议管理 Supervisor。
2. 进程管理：Supervisor通过策略契约管理策略二进制。
3. 策略实现：每个策略自行管理 BPF代码、工具链和兼容性。

核心组件：

| 组件 | 职责 |
|---|---|
| `scx_supervisord` | 配置、状态机、策略进程、故障恢复、控制套接字 |
| `scx_policyctl` | 管理命令行客户端 |
| `scx_control_protocol` | 带版本的请求、响应和错误类型 |
| `scx_policy_sdk` | 核心侧策略契约参考实现及兼容测试 |

## 2. 生命周期与切换

```text
Idle -> Loading -> Running -> Stopping -> Idle
          │           │
          └-> Failed <-┘
                │
                ├-> Recovering -> Running
                └-> fallback policy
```

- `Loading`：策略进程已经创建，正在等待就绪。
- `Running`：进程通过配置的就绪检查。
- `Stopping`：Supervisor发送 `SIGTERM` 并等待退出，超时后发送 `SIGKILL`。
- `Failed`：启动失败、就绪超时或运行中异常退出。
- `Recovering`：按照 `restart_delay_ms` 和 `max_restart_count` 重试。

执行 `switch` 时，Supervisor先验证目标策略，再停止当前策略并启动目标策略。
目标启动失败时，优先启动配置的 `fallback_policy`，否则尝试恢复原策略。切换
不是两个 sched_ext策略同时运行；旧策略退出后到新策略 attach前，内核会暂时
恢复默认 fair调度。

## 3. 控制协议 v1

控制协议通过 Unix流式套接字传输，每行一个 JSON对象。默认路径：

```text
/run/scx-supervisor/scx-supervisord.sock
```

请求示例：

```json
{"version":1,"id":"42","method":"switch","params":{"policy":"simple"}}
```

支持的方法：

```text
status
list
start {"policy":"simple"}
start {"policy":null}
stop
restart
switch {"policy":"simple"}
reload
```

成功响应：

```json
{"version":1,"id":"42","ok":true,"result":{"policy":"simple"}}
```

错误响应：

```json
{"version":1,"id":"42","ok":false,"error":{"code":"policy_not_found","message":"policy 'missing' is not registered"}}
```

稳定错误码包括 `invalid_request`、`unsupported_version`、
`policy_not_found`、`already_running`、`not_running`、`spawn_failed`、
`startup_timeout`、`config_error` 和 `internal_error`。客户端应根据 `code`
执行逻辑，只将 `message` 用于诊断。

增加可选字段保持向后兼容；删除字段、改变字段含义或命令语义时必须升级协议
版本。

## 4. 策略契约 v1

Supervisor按以下方式启动策略：

```text
<binary> [args...] --config <FILE>
```

并设置：

| 环境变量 | 含义 |
|---|---|
| `SCX_SUPERVISOR_POLICY_NAME` | 策略注册名称 |
| `SCX_SUPERVISOR_STATUS_PATH` | 当前进程独占的状态文件路径 |
| `SCX_SUPERVISOR_PROTOCOL_VERSION` | 策略契约版本，当前为 `1` |

信号与退出码：

| 项目 | 约定 |
|---|---|
| `SIGTERM` | detach BPF、恢复策略修改的系统状态并退出 |
| `SIGINT` | 独立运行时与 `SIGTERM` 行为一致 |
| `SIGKILL` | 只由 Supervisor在停止超时后使用 |
| `0` | 正常退出 |
| `1` | 配置错误 |
| `2` | BPF open、load或 attach失败 |
| `3` | 运行时错误 |

就绪模式：

- `process`：进程创建且没有立即退出即视为就绪，用于兼容已有调度器。
- `status-file`：策略必须原子写入状态文件，只有 BPF成功 attach后才能报告
  `ready`。

状态文档示例：

```json
{"version":1,"state":"ready","pid":1234,"details":{"slice_us":20000}}
```

允许的状态为 `starting`、`ready`、`stopping` 和 `error`。写入时应先在同一
目录生成临时文件，再通过 rename覆盖目标文件。

## 5. 策略注册配置

```toml
[policies.simple]
binary = "/usr/libexec/scx-supervisor/scx_simple"
args = []
config = "/etc/scx-supervisor/simple.toml"
readiness = "status-file"
startup_timeout_ms = 5000
stop_timeout_ms = 5000
```

核心服务可以在 `default.policy` 为空时以 `Idle` 状态运行，因此不强制安装
任何策略。

## 6. 仓库结构

```text
crates/             核心服务、客户端和协议
policies/           相互独立的策略 workspace
service/            守护进程配置和 systemd单元
packaging/          RPM、策略包和发布脚本
third_party/scx/    仓库级来源、许可证和补丁记录
tools/              策略创建及兼容性检查工具
```

每个策略拥有自己的 `Cargo.toml`、`Cargo.lock` 和兼容性声明，不能通过路径
依赖引用策略目录之外的代码。
