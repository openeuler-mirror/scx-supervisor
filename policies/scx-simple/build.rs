// SPDX-License-Identifier: MulanPSL-2.0
// build.rs — scx_simple: 编译 simple.bpf.c 生成 BPF skeleton

fn main() {
    scx_cargo::BpfBuilder::new()
        .unwrap()
        .enable_intf("src/bpf/intf.h", "bpf_intf.rs")
        .enable_skel("src/bpf/simple.bpf.c", "simple")
        .build()
        .unwrap();
}
