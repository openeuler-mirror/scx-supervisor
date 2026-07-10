<!-- SPDX-License-Identifier: GPL-2.0-only -->

# CPU Frequency Manager

`cpufreqmgr.rs` 是一个用于管理 CPU 频率调节策略的模块，它提供了一组功能来控制和查询 CPU 的频率调节器（governor）。

## 功能概述

该模块允许您：

- 检查系统是否支持 CPU 频率调节
- 初始化 CPU 频率管理器并构建缓存
- 获取 CPU 的频率信息（当前频率、最小频率、最大频率等）
- 为特定的 CPU 或 CPU 组（通过 cpumask 指定）设置频率调节策略
- 查询可用的频率调节器

## 主要 API

### 频率调节策略

`CpuFreqPolicy` 枚举定义了可用的 CPU 频率调节策略：

- `Performance`：性能模式，将 CPU 设置为最大频率
- `Powersave`：省电模式，将 CPU 设置为最小频率
- `Ondemand`：按需模式，根据负载动态调整频率
- `Conservative`：保守模式，根据负载逐渐调整频率
- `Schedutil`：调度器利用模式，使用调度器信息调整频率
- `Userspace`：用户空间模式，允许用户空间控制频率

### 主要函数

#### 初始化和检查

```rust
// 检查系统是否支持 CPU 频率调节
pub fn is_cpufreq_supported() -> bool

// 初始化 CPU 频率管理器并构建缓存
pub fn cpufreq_init() -> Result<usize>
```

#### 获取频率信息

```rust
// 获取指定 CPU 的详细频率信息
pub fn get_cpu_freq_info(cpu_num: usize) -> Result<CpuFreqInfo>

// 获取指定 cpumask 中所有 CPU 的频率信息
pub fn get_cpufreq_info(cpumask: &Cpumask) -> Result<GetFreqInfoResult>

// 获取当前缓存的 CPU 频率信息
pub fn get_cached_cpufreq_info() -> HashMap<usize, CpuFreqCache>
```

#### 设置频率策略

```rust
// 为指定 cpumask 中的所有 CPU 设置频率调节策略
pub fn set_cpufreq_policy(cpumask: &Cpumask, policy: CpuFreqPolicy) -> Result<SetPolicyResult>
```

### 数据结构

#### CpuFreqInfo

包含 CPU 频率的详细信息：

```rust
pub struct CpuFreqInfo {
    pub policy_id: usize,       // CPU 所属的策略 ID
    pub current_freq: u64,      // 当前频率（kHz）
    pub min_freq: u64,          // 最小频率（kHz）
    pub max_freq: u64,          // 最大频率（kHz）
    pub governor: String,       // 当前频率调节器
    pub available_governors: Vec<String>, // 可用的频率调节器列表
}
```

#### SetPolicyResult

设置频率策略的结果：

```rust
pub struct SetPolicyResult {
    pub success_count: usize,   // 成功处理的 CPU 数量
    pub errors: HashMap<usize, anyhow::Error>, // CPU ID 到错误的映射
}
```

#### GetFreqInfoResult

获取频率信息的结果：

```rust
pub struct GetFreqInfoResult {
    pub info: HashMap<usize, CpuFreqInfo>,   // CPU ID 到频率信息的映射
    pub errors: HashMap<usize, anyhow::Error>, // CPU ID 到错误的映射
}
```

## 使用示例

### 初始化 CPU 频率管理器

```rust
use scx_utils::cpufreqmgr;

fn main() -> Result<()> {
    // 检查系统是否支持 CPU 频率调节
    if !cpufreqmgr::is_cpufreq_supported() {
        println!("系统不支持 CPU 频率调节");
        return Ok(());
    }

    // 初始化 CPU 频率管理器
    let cpu_count = cpufreqmgr::cpufreq_init()?;
    println!("成功初始化了 {} 个 CPU 的频率管理", cpu_count);

    Ok(())
}
```

### 获取 CPU 频率信息

```rust
use scx_utils::cpufreqmgr;
use scx_utils::Cpumask;

fn main() -> Result<()> {
    // 初始化 CPU 频率管理器
    cpufreqmgr::cpufreq_init()?;

    // 获取 CPU 0 的频率信息
    let cpu0_info = cpufreqmgr::get_cpu_freq_info(0)?;
    println!("CPU 0 频率信息: {:?}", cpu0_info);

    // 获取所有在线 CPU 的频率信息
    let online_cpus = Cpumask::from_cpulist("0-3")?; // 假设 CPU 0-3 在线
    let freq_info = cpufreqmgr::get_cpufreq_info(&online_cpus)?;

    for (cpu_id, info) in &freq_info.info {
        println!("CPU {}: 当前频率 = {} MHz, 调节器 = {}",
                 cpu_id,
                 info.current_freq / 1000,
                 info.governor);
    }

    Ok(())
}
```

### 设置 CPU 频率策略

```rust
use scx_utils::cpufreqmgr::{self, CpuFreqPolicy};
use scx_utils::Cpumask;

fn main() -> Result<()> {
    // 初始化 CPU 频率管理器
    cpufreqmgr::cpufreq_init()?;

    // 为 CPU 0 设置性能模式
    let cpu0_mask = Cpumask::from_cpulist("0")?;
    let result = cpufreqmgr::set_cpufreq_policy(&cpu0_mask, CpuFreqPolicy::Performance)?;
    println!("成功设置了 {} 个 CPU 的频率策略", result.success_count);

    // 为 CPU 1-3 设置省电模式
    let cpu1_3_mask = Cpumask::from_cpulist("1-3")?;
    let result = cpufreqmgr::set_cpufreq_policy(&cpu1_3_mask, CpuFreqPolicy::Powersave)?;
    println!("成功设置了 {} 个 CPU 的频率策略", result.success_count);

    // 检查设置后的频率信息
    let all_cpus = Cpumask::from_cpulist("0-3")?;
    let freq_info = cpufreqmgr::get_cpufreq_info(&all_cpus)?;

    for (cpu_id, info) in &freq_info.info {
        println!("CPU {}: 调节器 = {}", cpu_id, info.governor);
    }

    Ok(())
}
```

## 注意事项

1. 需要 root 权限才能修改 CPU 频率调节策略
2. 不同系统支持的频率调节器可能不同，可以通过 `get_available_governors()` 查询
3. 该模块会缓存 CPU 频率信息以提高性能，如果外部程序修改了频率设置，可能需要重新调用 `cpufreq_init()` 刷新缓存
4. 在某些系统上，多个 CPU 可能共享同一个频率策略，该模块会自动处理这种情况
