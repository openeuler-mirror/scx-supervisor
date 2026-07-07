// SPDX-License-Identifier: GPL-2.0-only
// Copyright (c) Meta Platforms, Inc. and affiliates.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};

include!("clang_info.rs");

const BPF_H: &str = "bpf_h";
const DEFAULT_VMLINUX_BTF: &str = "/sys/kernel/btf/vmlinux";

pub struct Builder;

impl Builder {
    pub fn new() -> Self {
        Builder
    }

    fn generate_vmlinux_h(btf: &Path, output: &Path) -> Result<()> {
        let bpftool = env::var("BPFTOOL").unwrap_or_else(|_| "bpftool".to_string());
        let output_file = File::create(output)
            .with_context(|| format!("Failed to create generated header {}", output.display()))?;
        let command_output = Command::new(&bpftool)
            .args(["btf", "dump", "file"])
            .arg(btf)
            .args(["format", "c"])
            .stdout(Stdio::from(output_file))
            .stderr(Stdio::piped())
            .output()
            .with_context(|| format!("Failed to run {bpftool}"))?;

        if !command_output.status.success() {
            let _ = fs::remove_file(output);
            bail!(
                "{} failed for {}: {}",
                bpftool,
                btf.display(),
                String::from_utf8_lossy(&command_output.stderr).trim()
            );
        }

        Ok(())
    }

    fn fallback_arches(kernel_target: &str) -> Vec<&str> {
        match kernel_target {
            "x86" => vec!["x86", "x86_64"],
            "arm64" => vec!["arm64", "aarch64"],
            target => vec![target],
        }
    }

    fn extract_fallback_vmlinux_h(kernel_target: &str, output: &Path) -> Result<Option<PathBuf>> {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
        let vmlinux_dir = manifest_dir.join("../../src/vmlinux");
        if !vmlinux_dir.is_dir() {
            return Ok(None);
        }
        println!("cargo:rerun-if-changed={}", vmlinux_dir.display());

        for arch in Self::fallback_arches(kernel_target) {
            let pattern = vmlinux_dir
                .join(format!("vmlinux-{arch}-*.tar.zst"))
                .to_string_lossy()
                .into_owned();
            let mut archives = glob::glob(&pattern)
                .with_context(|| format!("Invalid fallback archive pattern {pattern}"))?
                .filter_map(std::result::Result::ok)
                .collect::<Vec<_>>();
            archives.sort();

            for archive_path in archives.into_iter().rev() {
                println!("cargo:rerun-if-changed={}", archive_path.display());
                let archive_file = File::open(&archive_path).with_context(|| {
                    format!("Failed to open fallback archive {}", archive_path.display())
                })?;
                let decoder = ruzstd::decoding::StreamingDecoder::new(archive_file)
                    .map_err(|err| anyhow!("Failed to decode {}: {err}", archive_path.display()))?;
                let output_dir = output
                    .parent()
                    .ok_or_else(|| anyhow!("Invalid vmlinux.h output path {}", output.display()))?;

                let _ = fs::remove_file(output);
                tar::Archive::new(decoder)
                    .unpack(output_dir)
                    .with_context(|| {
                        format!(
                            "Failed to extract fallback archive {} into {}",
                            archive_path.display(),
                            output_dir.display()
                        )
                    })?;

                if output.is_file() {
                    return Ok(Some(archive_path));
                }

                bail!(
                    "Fallback archive {} does not contain vmlinux.h at its root",
                    archive_path.display()
                );
            }
        }

        Ok(None)
    }

    fn validate_vmlinux_h(path: &Path) -> Result<String> {
        let mut contents = String::new();
        File::open(path)
            .with_context(|| format!("Failed to open {}", path.display()))?
            .read_to_string(&mut contents)
            .with_context(|| format!("Failed to read {}", path.display()))?;

        let required_definitions = [
            "struct sched_ext_ops",
            "enum scx_consts",
            "enum scx_exit_kind",
        ];
        let missing = required_definitions
            .into_iter()
            .filter(|definition| !contents.contains(definition))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            bail!(
                "{} is missing required sched_ext definitions: {}. \
                 The source kernel may not support sched_ext, or its BTF data may be stale",
                path.display(),
                missing.join(", ")
            );
        }

        Ok(contents)
    }

    fn resolve_vmlinux_h(&self, kernel_target: &str) -> Result<(PathBuf, String)> {
        println!("cargo:rerun-if-env-changed=VMLINUX_H");
        println!("cargo:rerun-if-env-changed=VMLINUX_BTF");
        println!("cargo:rerun-if-env-changed=BPFTOOL");

        let output = PathBuf::from(env::var("OUT_DIR")?)
            .join("vmlinux")
            .join("arch")
            .join(kernel_target)
            .join("vmlinux.h");
        fs::create_dir_all(
            output
                .parent()
                .ok_or_else(|| anyhow!("Invalid vmlinux.h output path {}", output.display()))?,
        )
        .with_context(|| format!("Failed to create directory for {}", output.display()))?;

        if let Ok(source) = env::var("VMLINUX_H") {
            let source = PathBuf::from(source);
            println!("cargo:rerun-if-changed={}", source.display());
            if !source.is_file() {
                bail!(
                    "VMLINUX_H does not point to a readable file: {}",
                    source.display()
                );
            }
            if source != output {
                fs::copy(&source, &output).with_context(|| {
                    format!(
                        "Failed to copy VMLINUX_H from {} to {}",
                        source.display(),
                        output.display()
                    )
                })?;
            }
            let contents = Self::validate_vmlinux_h(&output)?;
            return Ok((output, contents));
        }

        let btf = PathBuf::from(
            env::var("VMLINUX_BTF").unwrap_or_else(|_| DEFAULT_VMLINUX_BTF.to_string()),
        );
        println!("cargo:rerun-if-changed={}", btf.display());
        match Self::generate_vmlinux_h(&btf, &output) {
            Ok(()) => match Self::validate_vmlinux_h(&output) {
                Ok(contents) => return Ok((output, contents)),
                Err(err) => {
                    println!(
                        "cargo:warning=Generated vmlinux.h from {} is incompatible: {err:#}",
                        btf.display()
                    );
                    let _ = fs::remove_file(&output);
                }
            },
            Err(err) => {
                println!(
                    "cargo:warning=Could not generate vmlinux.h from {}: {err:#}",
                    btf.display()
                );
            }
        }

        if let Some(archive) = Self::extract_fallback_vmlinux_h(kernel_target, &output)? {
            println!(
                "cargo:warning=Using fallback vmlinux.h from {}",
                archive.display()
            );
            let contents = Self::validate_vmlinux_h(&output)?;
            return Ok((output, contents));
        }

        bail!(
            "Unable to obtain a sched_ext-compatible vmlinux.h.\n\
             Tried:\n\
               1. VMLINUX_H (not set)\n\
               2. {} via {}\n\
               3. src/vmlinux fallback archives\n\
             Install bpftool and expose kernel BTF, or run:\n\
               VMLINUX_H=/path/to/vmlinux.h cargo build --workspace",
            btf.display(),
            env::var("BPFTOOL").unwrap_or_else(|_| "bpftool".to_string())
        )
    }

    fn gen_bpf_h(&self, vmlinux_h: &Path, kernel_target: &str) -> Result<()> {
        let out_dir = env::var("OUT_DIR")?;
        let file = File::create(PathBuf::from(&out_dir).join(format!("{BPF_H}.tar")))?;
        let mut archive = tar::Builder::new(file);

        archive.follow_symlinks(false);
        archive.append_dir_all(".", BPF_H)?;
        archive.append_path_with_name(vmlinux_h, format!("arch/{kernel_target}/vmlinux.h"))?;
        archive.finish()?;

        for entry in walkdir::WalkDir::new(BPF_H) {
            let entry = entry?;
            if !entry.file_type().is_dir() {
                println!("cargo:rerun-if-changed={}", entry.path().display());
            }
        }

        Ok(())
    }

    fn gen_bindings(&self, vmlinux_h_path: &Path, vmlinux_h: &str) -> Result<()> {
        let out_dir = env::var("OUT_DIR")?;
        let bindings = bindgen::Builder::default()
            .header_contents(&vmlinux_h_path.to_string_lossy(), vmlinux_h)
            .allowlist_type("scx_exit_kind")
            .allowlist_type("scx_consts")
            .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
            .generate()
            .map_err(|_| {
                anyhow!(
                    "Unable to generate bindings from {}",
                    vmlinux_h_path.display()
                )
            })?;

        bindings
            .write_to_file(PathBuf::from(&out_dir).join("bindings.rs"))
            .context("Couldn't write bindings")?;
        Ok(())
    }

    fn try_build(&self) -> Result<()> {
        let kernel_target = ClangInfo::new()?.kernel_target()?;
        let (vmlinux_h_path, vmlinux_h) = self.resolve_vmlinux_h(&kernel_target)?;
        self.gen_bpf_h(&vmlinux_h_path, &kernel_target)?;
        self.gen_bindings(&vmlinux_h_path, &vmlinux_h)?;
        Ok(())
    }

    pub fn build(self) {
        if let Err(err) = self.try_build() {
            panic!("{err:#}");
        }
    }
}
