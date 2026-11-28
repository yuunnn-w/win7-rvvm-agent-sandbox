// SPDX-License-Identifier: GPL-3.0-only
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(mut command: Command, description: &str) {
    let status = command
        .status()
        .unwrap_or_else(|e| panic!("failed to run {}: {}", description, e));
    if !status.success() {
        panic!("{} failed with {}", description, status);
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=AGENT_VM_FIRMWARE");
    println!("cargo:rerun-if-env-changed=RVVM_DIR");
    println!("cargo:rerun-if-env-changed=RVVM_LIB_DIR");
    println!("cargo:rerun-if-env-changed=LIBSSH2_LIB_DIR");
    println!("cargo:rerun-if-env-changed=LIBSSH2_DEPS");
    println!("cargo:rerun-if-changed=csrc/rvvm_shim.c");

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let firmware = env::var_os("AGENT_VM_FIRMWARE");
    if env::var_os("CARGO_FEATURE_RVVM").is_some() && firmware.is_none() {
        panic!("the rvvm feature requires AGENT_VM_FIRMWARE=/absolute/path/to/fw_payload.bin");
    }
    let target = out.join("firmware.bin");
    match firmware {
        Some(path) => {
            fs::copy(&path, &target).unwrap_or_else(|e| panic!("cannot copy firmware: {}", e));
        }
        None => fs::write(&target, []).expect("write empty firmware marker"),
    }

    if env::var_os("CARGO_FEATURE_RVVM").is_some() {
        build_rvvm_shim(&out);
    }
    if env::var_os("CARGO_FEATURE_SSH").is_some() {
        let lib = env::var("LIBSSH2_LIB_DIR").expect("ssh feature requires LIBSSH2_LIB_DIR");
        println!("cargo:rerun-if-changed={}/libssh2.a", lib);
        println!("cargo:rustc-link-search=native={}", lib);
        println!("cargo:rustc-link-lib=static=ssh2");
        for dep in env::var("LIBSSH2_DEPS")
            .unwrap_or_default()
            .split_whitespace()
        {
            println!("cargo:rustc-link-lib={}", dep);
        }
    }
}

fn build_rvvm_shim(out: &Path) {
    let rvvm = env::var("RVVM_DIR").expect("rvvm feature requires RVVM_DIR");
    let lib = env::var("RVVM_LIB_DIR").expect("rvvm feature requires RVVM_LIB_DIR");
    println!("cargo:rerun-if-changed={}/librvvm_static.a", lib);
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let cc = env::var("CC").unwrap_or_else(|_| {
        if target_os == "windows" {
            "x86_64-w64-mingw32-gcc".into()
        } else {
            "cc".into()
        }
    });
    let ar = env::var("AR").unwrap_or_else(|_| {
        if target_os == "windows" {
            "x86_64-w64-mingw32-ar".into()
        } else {
            "ar".into()
        }
    });
    let object = out.join("rvvm_shim.o");
    let archive = out.join("libagent_rvvm_shim.a");

    let mut compile = Command::new(cc);
    compile
        .args([
            "-std=c99",
            "-O2",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-DRVVM_STATIC",
            "-D_FILE_OFFSET_BITS=64",
        ])
        .arg(format!("-I{}/include", rvvm))
        .arg(format!("-I{}/src", rvvm))
        .arg(format!("-I{}/src/util", rvvm))
        .arg("-c")
        .arg("csrc/rvvm_shim.c")
        .arg("-o")
        .arg(&object);
    run(compile, "C shim compilation");

    let mut archive_cmd = Command::new(ar);
    archive_cmd.arg("crs").arg(&archive).arg(&object);
    run(archive_cmd, "C shim archiving");

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", lib);
    println!("cargo:rustc-link-lib=static=agent_rvvm_shim");
    println!("cargo:rustc-link-lib=static=rvvm_static");
    match target_os.as_str() {
        "windows" => {
            for lib in ["ws2_32", "advapi32", "userenv", "ntdll"] {
                println!("cargo:rustc-link-lib={}", lib);
            }
        }
        "linux" => {
            for lib in ["pthread", "dl", "m"] {
                println!("cargo:rustc-link-lib={}", lib);
            }
        }
        other => panic!("unsupported rvvm target OS: {}", other),
    }
}
