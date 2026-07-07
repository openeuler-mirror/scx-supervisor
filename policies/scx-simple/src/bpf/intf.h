/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * Copyright (c) 2025 yusj86 <yusj86@chinaunicom.cn>
 */
#ifndef __INTF_H
#define __INTF_H

#define MAX(x, y) ((x) > (y) ? (x) : (y))
#define MIN(x, y) ((x) < (y) ? (x) : (y))

#ifndef __VMLINUX_H__
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long u64;

typedef signed char s8;
typedef signed short s16;
typedef signed int s32;
typedef signed long s64;

typedef int pid_t;
#endif /* __VMLINUX_H__ */

// /* 用于与 BPF 程序通信的参数结构 */
// struct cpu_arg {
//     s32 cpu_id;
// };

#endif /* __INTF_H */
