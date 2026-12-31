use std::env;
use std::path::Path;
use std::process::Command;

const LIBSWISSEPH_DIR: &str = "libswisseph";

const CORE_SWISSEPH_C_FILES: &[&str] = &[
    "swedate.c",
    "swehouse.c",
    "swemmoon.c",
    "swemplan.c",
    "sweph.c",
    "swephlib.c",
    "swecl.c",
    "swehel.c",
];

const NATIVE_ONLY_C_FILES: &[&str] = &["swejpl.c"];

const WASM_ONLY_C_FILES: &[&str] = &["wasm_shims.c"];

/// The C library functions `wasm_shims.c` stands in for on wasm. Each is
/// renamed `swisseph_wasm_<name>` in every Swiss Ephemeris C file, so
/// Swiss Ephemeris calls its own shims and the library exports no C library
/// names: another library in the same wasm module may bring its own
/// `malloc` or `strcmp` (tree-sitter's, for example), and Swiss
/// Ephemeris's file functions read its in-memory files, which another
/// library's must not replace. `isdigit` keeps its name: the WASI
/// `ctype.h` defines it as a macro that refers to `isdigit` by name.
const WASM_SHIM_FUNCTIONS: &[&str] = &[
    "sprintf", "toupper", "tolower", "strcpy", "strcat", "strchr", "memchr", "strncmp", "strstr",
    "strcmp", "strncpy", "strrchr", "strpbrk", "atoi", "atol", "atof", "getenv", "rewind", "fopen",
    "fclose", "fgets", "fread", "fseek", "ftell", "malloc", "free", "strdup",
];

const VFS_C_FILES: &[&str] = &["vfs/swevfs.c"];

const VFS_STDIO_C_FILES: &[&str] = &["vfs/swevfs_stdio.c"];

const SYS_SHIM_C_FILES: &[&str] = &[
    "c_shims/swevfs_default_null.c",
    "c_shims/no_jpl_compat.c",
    "c_shims/stdio_noop.c",
];

fn wasi_sysroot() -> Option<String> {
    env::var("WASI_SYSROOT").ok().or_else(|| {
        env::var("WASI_SDK_PATH")
            .ok()
            .map(|p| format!("{p}/share/wasi-sysroot"))
    })
}

/// A wasi-sdk installed where it usually is, for a build with neither
/// `WASI_SYSROOT` nor `WASI_SDK_PATH` set (a Trunk build's own Rust step
/// runs in Trunk's environment, which a pre-build hook cannot change):
/// wasi-sdk's default `/opt/wasi-sdk`, then the newest
/// `$HOME/.local/opt/wasi-sdk*`. `SWISSEPH_WASI_SEARCH=0` turns this off,
/// for a check that a build needs no C sysroot.
fn installed_wasi_sysroot() -> Option<String> {
    if env::var("SWISSEPH_WASI_SEARCH").is_ok_and(|value| value == "0") {
        return None;
    }
    let mut sdks = vec![std::path::PathBuf::from("/opt/wasi-sdk")];
    if let Some(home) = env::var_os("HOME") {
        let opt = Path::new(&home).join(".local/opt");
        let mut found: Vec<(Vec<u32>, std::path::PathBuf)> = std::fs::read_dir(&opt)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let version = name.strip_prefix("wasi-sdk")?;
                // `wasi-sdk-32.0-x86_64-linux`: compared by its numbers.
                let numbers = version
                    .split(|c: char| !c.is_ascii_digit())
                    .filter_map(|part| part.parse().ok())
                    .collect();
                Some((numbers, entry.path()))
            })
            .collect();
        found.sort();
        sdks.extend(found.into_iter().rev().map(|(_, path)| path));
    }
    sdks.into_iter()
        .map(|sdk| sdk.join("share/wasi-sysroot"))
        .find(|sysroot| sysroot.join("include").is_dir())
        .map(|sysroot| sysroot.display().to_string())
}

fn detect_wasi_sysroot_from_compiler(compiler: &Path, clang_target: &str) -> Option<String> {
    let try_run = |args: &[&str]| -> Option<String> {
        let out = Command::new(compiler).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }

        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            return None;
        }

        if Path::new(&s).exists() {
            Some(s)
        } else {
            None
        }
    };

    try_run(&["--print-sysroot"])
        .or_else(|| try_run(&[&format!("--target={clang_target}"), "--print-sysroot"]))
}

fn print_rerun_directives() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=wrapper.h");
    println!("cargo:rerun-if-changed={LIBSWISSEPH_DIR}");
    println!("cargo:rerun-if-changed=c_shims");

    println!("cargo:rerun-if-env-changed=WASI_SYSROOT");
    println!("cargo:rerun-if-env-changed=WASI_SDK_PATH");
    println!("cargo:rerun-if-env-changed=SWISSEPH_WASI_SEARCH");
    println!("cargo:rerun-if-env-changed=CC_FORCE_DISABLE");
    println!("cargo:rerun-if-env-changed=CC_ENABLE_DEBUG_OUTPUT");

    println!("cargo:rerun-if-env-changed=CFLAGS");
    println!("cargo:rerun-if-env-changed=CFLAGS_wasm32_unknown_unknown");
    println!("cargo:rerun-if-env-changed=CFLAGS_wasm32_wasip1");
    println!("cargo:rerun-if-env-changed=CFLAGS_wasm32_wasi");

    println!("cargo:rerun-if-env-changed=RUSTFLAGS");
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS");
}

fn ensure_libswisseph_checkout() {
    let required_file = Path::new(LIBSWISSEPH_DIR).join("sweph.c");

    if required_file.exists() {
        return;
    }

    let status = Command::new("git")
        .args([
            "submodule",
            "update",
            "--init",
            "--recursive",
            LIBSWISSEPH_DIR,
        ])
        .status();

    match status {
        Ok(s) if s.success() && required_file.exists() => {}
        Ok(s) => {
            panic!(
                "{LIBSWISSEPH_DIR} submodule is missing or incomplete. \
                 Expected {}. \
                 Tried to initialize it, but git exited with status {s}. \
                 Run: git submodule update --init --recursive",
                required_file.display()
            );
        }
        Err(e) => {
            panic!(
                "{LIBSWISSEPH_DIR} submodule is missing or incomplete. \
                 Expected {}. \
                 Could not run git: {e}. \
                 Run: git submodule update --init --recursive",
                required_file.display()
            );
        }
    }
}

fn configure_common_build(build: &mut cc::Build, target: &str) {
    build.warnings(false);
    build.target(target);

    build.include(LIBSWISSEPH_DIR);

    let vfs_include_dir = Path::new(LIBSWISSEPH_DIR).join("vfs");
    if vfs_include_dir.exists() {
        build.include(vfs_include_dir);
    }

    build.include("c_shims");

    // Match upstream sweph-wasm behavior.
    build.define("USECASE", "2");

    // Avoid dladdr()/dlfcn-dependent library path logic.
    build.define("NO_SWE_GLP", None);

    // Keep file offsets sane on native Unix-style targets.
    build.define("_FILE_OFFSET_BITS", "64");
}

fn configure_wasm_c_build(build: &mut cc::Build, sysroot: Option<&str>) {
    let Some(sysroot) = sysroot else {
        panic!(
            "Building Swiss Ephemeris C code for wasm requires a C sysroot. \
             Install wasi-sdk (https://github.com/WebAssembly/wasi-sdk/releases) in \
             /opt/wasi-sdk or $HOME/.local/opt, or set WASI_SYSROOT directly, or set \
             WASI_SDK_PATH so build.rs can use $WASI_SDK_PATH/share/wasi-sysroot."
        );
    };

    build.flag(format!("--sysroot={sysroot}"));

    let include_root = Path::new(sysroot).join("include");
    let wasip1_include = include_root.join("wasm32-wasip1");
    let wasi_include = include_root.join("wasm32-wasi");
    let plain_include = include_root.clone();

    if wasip1_include.exists() {
        build.include(wasip1_include);
    } else if wasi_include.exists() {
        build.include(wasi_include);
    } else if plain_include.join("math.h").exists() {
        build.include(plain_include);
    } else {
        panic!(
            "Could not find WASI libc headers under {}. \
             Expected include/wasm32-wasip1, include/wasm32-wasi, or direct headers like include/math.h.",
            include_root.display()
        );
    }
}

fn wasm_rustflags_enable_threads() -> bool {
    let target_flags =
        env::var("CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS").unwrap_or_default();
    let rustflags = env::var("RUSTFLAGS").unwrap_or_default();

    let combined = format!("{target_flags} {rustflags}");

    combined.contains("+atomics")
        || combined.contains("--shared-memory")
        || combined.contains("shared-memory")
}

fn configure_wasm_threaded_c_flags(build: &mut cc::Build) {
    if wasm_rustflags_enable_threads() {
        build.flag("-matomics");
        build.flag("-mbulk-memory");
        build.flag("-mmutable-globals");
    }
}

fn configure_wasm_private_shims(build: &mut cc::Build) {
    for name in WASM_SHIM_FUNCTIONS {
        build.define(name, format!("swisseph_wasm_{name}").as_str());
    }
}

fn configure_wasm_no_jpl(build: &mut cc::Build) {
    build.define("NO_JPL", None);
    build.define("SE_NO_JPL", None);

    build.flag("-include");
    build.flag("c_shims/no_jpl_compat.h");
}

fn add_required_c_files(build: &mut cc::Build, dir: impl AsRef<Path>, files: &[&str]) -> usize {
    let dir = dir.as_ref();

    if !dir.exists() {
        panic!("C source directory does not exist: {}", dir.display());
    }

    let mut added = 0usize;

    for file in files {
        let path = dir.join(file);

        if !path.exists() {
            panic!("Required C source file does not exist: {}", path.display());
        }

        build.file(path);
        added += 1;
    }

    added
}

fn add_optional_c_files(build: &mut cc::Build, dir: impl AsRef<Path>, files: &[&str]) -> usize {
    let dir = dir.as_ref();

    if !dir.exists() {
        panic!("C source directory does not exist: {}", dir.display());
    }

    let mut added = 0usize;

    for file in files {
        let path = dir.join(file);

        if path.exists() {
            build.file(path);
            added += 1;
        }
    }

    added
}

fn main() {
    print_rerun_directives();
    ensure_libswisseph_checkout();

    let target = env::var("TARGET").unwrap_or_default();

    let is_wasm_target = target.starts_with("wasm32");
    let is_wasi_target = target.starts_with("wasm32-wasi") || target.starts_with("wasm32-wasip1");

    let feature_vfs = env::var_os("CARGO_FEATURE_VFS").is_some();
    let feature_wasi = env::var_os("CARGO_FEATURE_WASI").is_some();

    let mut cfg = cc::Build::new();
    configure_common_build(&mut cfg, &target);

    if is_wasm_target {
        configure_wasm_no_jpl(&mut cfg);
        configure_wasm_threaded_c_flags(&mut cfg);
        configure_wasm_private_shims(&mut cfg);
    }

    let mut added_files = 0usize;

    added_files += add_required_c_files(&mut cfg, LIBSWISSEPH_DIR, CORE_SWISSEPH_C_FILES);

    if is_wasm_target {
        added_files += add_required_c_files(&mut cfg, ".", &["c_shims/no_jpl_compat.c"]);
        added_files += add_optional_c_files(&mut cfg, LIBSWISSEPH_DIR, WASM_ONLY_C_FILES);
    } else {
        added_files += add_required_c_files(&mut cfg, LIBSWISSEPH_DIR, NATIVE_ONLY_C_FILES);
    }

    if feature_vfs || feature_wasi {
        if feature_wasi {
            cfg.define("SE_USE_VFS", None);
        }
        added_files += add_required_c_files(&mut cfg, LIBSWISSEPH_DIR, VFS_C_FILES);

        if is_wasi_target {
            added_files += add_required_c_files(&mut cfg, LIBSWISSEPH_DIR, VFS_STDIO_C_FILES);
        } else {
            added_files += add_required_c_files(&mut cfg, ".", SYS_SHIM_C_FILES);
        }
    }

    // Even for wasm32-unknown-unknown, clang needs libc headers such as
    // math.h, string.h, stdlib.h, and stdint.h when compiling C. We use the
    // WASI SDK sysroot as the C header/sysroot provider without changing the
    // Rust target to WASI.
    if is_wasm_target {
        let resolved_wasm_c_sysroot = wasi_sysroot()
            .or_else(|| {
                let compiler = cc::Build::new().target(&target).get_compiler();
                detect_wasi_sysroot_from_compiler(compiler.path(), &target)
            })
            .or_else(installed_wasi_sysroot);

        configure_wasm_c_build(&mut cfg, resolved_wasm_c_sysroot.as_deref());
    }

    if added_files == 0 {
        panic!(
            "No C source files were added to the swisseph build. \
             Check that {LIBSWISSEPH_DIR}/ is initialized and contains Swiss Ephemeris C sources."
        );
    }

    cfg.compile("swisseph");

    // libm is not available on WASI or wasm32-unknown-unknown.
    if !target.contains("msvc")
        && !target.starts_with("wasm32-unknown-unknown")
        && !target.starts_with("wasm32-wasi")
        && !target.starts_with("wasm32-wasip1")
    {
        println!("cargo:rustc-link-lib=m");
    }

    println!("cargo:rustc-link-lib=static=swisseph");
}
