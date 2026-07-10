/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * Copyright (c) 2025 yusj86 <yusj86@chinaunicom.cn>
 *
 * A simple FIFO scheduler implementation using sched_ext.
 *
 * This scheduler demonstrates the basic concepts of sched_ext:
 * - Tasks are enqueued to a shared FIFO queue
 * - Tasks are dispatched in FIFO order
 * - Simple time slice management
 */

#include <scx/common.bpf.h>
#include "intf.h"

char _license[] SEC("license") = "GPL";

/*
 * Define struct user_exit_info which is shared between BPF and userspace
 * to communicate the exit status.
 */
UEI_DEFINE(uei);

/*
 * 调度器配置参数 (从用户空间设置)
 */
const volatile u64 slice_ns = 20000000ULL;  /* 默认时间片：20ms */

/*
 * 调度统计信息 (由 BPF 程序更新，用户空间读取)
 */
volatile u64 nr_enqueued, nr_dispatched, nr_running;

/*
 * 共享调度队列
 */
enum {
    SHARED_DSQ = 0,  /* 共享调度队列ID */
};

/*
 * CPU 选择函数：当任务被唤醒时调用
 *
 * @p: 被唤醒的任务
 * @prev_cpu: 任务之前运行的CPU
 * @wake_flags: 唤醒标志
 *
 * 返回: 建议的CPU ID，或负数表示让内核决定
 */
s32 BPF_STRUCT_OPS(simple_select_cpu, struct task_struct *p, s32 prev_cpu, u64 wake_flags)
{
    /*
     * 简单策略：优先使用之前的CPU以保持缓存局部性
     * 如果之前的CPU空闲，就使用它
     */
    if (scx_bpf_test_and_clear_cpu_idle(prev_cpu))
        return prev_cpu;

    /*
     * 如果之前的CPU忙，让内核为我们选择一个CPU
     */
    return prev_cpu;
}

/*
 * 任务入队函数：当任务需要被调度时调用
 *
 * @p: 需要调度的任务
 * @enq_flags: 入队标志
 */
void BPF_STRUCT_OPS(simple_enqueue, struct task_struct *p, u64 enq_flags)
{
    /*
     * 将任务加入共享FIFO队列
     * 使用默认时间片和vtime=0（FIFO顺序）
     */
    scx_bpf_dispatch(p, SHARED_DSQ, slice_ns, enq_flags);
    __sync_fetch_and_add(&nr_enqueued, 1);
}

/*
 * 任务分发函数：从队列中取出任务分配给CPU
 *
 * @cpu: 需要任务的CPU
 * @prev: 之前在该CPU上运行的任务（可能为NULL）
 */
void BPF_STRUCT_OPS(simple_dispatch, s32 cpu, struct task_struct *prev)
{
    /*
     * 尝试从共享队列分发一个任务到指定CPU
     * 如果队列为空，这个函数会直接返回，CPU会变成空闲状态
     */
    // scx_bpf_dsq_move_to_local(SHARED_DSQ);
    scx_bpf_consume(SHARED_DSQ);
    __sync_fetch_and_add(&nr_dispatched, 1);
}

/*
 * 任务开始运行时的回调
 */
void BPF_STRUCT_OPS(simple_running, struct task_struct *p)
{
    __sync_fetch_and_add(&nr_running, 1);
}

/*
 * 任务停止运行时的回调
 */
void BPF_STRUCT_OPS(simple_stopping, struct task_struct *p, bool runnable)
{
    /*
     * runnable=true: 任务仍然可运行，但被抢占了
     * runnable=false: 任务进入睡眠状态或退出
     */
}

/*
 * 调度器初始化函数
 */
s32 BPF_STRUCT_OPS_SLEEPABLE(simple_init)
{

    return scx_bpf_create_dsq(SHARED_DSQ, -1);
}

/*
 * 调度器退出清理函数
 */
void BPF_STRUCT_OPS(simple_exit, struct scx_exit_info *ei)
{
    UEI_RECORD(uei, ei);
}

/*
 * 定义调度器操作结构体
 * 这个结构体将被注册到内核中
 */
SEC(".struct_ops.link")
struct sched_ext_ops simple = {
    .select_cpu     = (void *)simple_select_cpu,
    .enqueue        = (void *)simple_enqueue,
    .dispatch       = (void *)simple_dispatch,
    .running        = (void *)simple_running,
    .stopping       = (void *)simple_stopping,
    .init           = (void *)simple_init,
    .exit           = (void *)simple_exit,
    .name           = "simple",
};
