//! This build script copies the `memory.x` file from the crate root into
//! a directory where the linker can always find it at build time.
//! For many projects this is optional, as the linker always searches the
//! project root directory -- wherever `Cargo.toml` is. However, if you
//! are using a workspace or have a more complicated build setup, this
//! build script becomes required. Additionally, by requesting that
//! Cargo re-run the build script whenever `memory.x` is changed,
//! updating `memory.x` ensures a rebuild of the application with the
//! new memory settings.

use std::{env, fs::File, io::Write, path::PathBuf};

fn main() {
    if env::var_os("CARGO_FEATURE_BLE_ADMIN").is_some() {
        println!(
            "cargo:warning=BLE local administration enabled. Use a unique high-entropy credential. Never share pairing or admin secrets."
        );
    }
    if env::var_os("CARGO_FEATURE_BLE_RADIO").is_some()
        && env::var_os("CARGO_FEATURE_BLE_ADMIN").is_none()
    {
        panic!("ble-radio also requires explicitly enabling ble-admin");
    }
    if env::var_os("CARGO_FEATURE_BLE_SERVICE").is_some() {
        println!(
            "cargo:warning=BENCH ONLY. Unlocked BLE service grants private key export, signing, reset and raw radio access."
        );
    }
    // Put `memory.x` in our output directory and ensure it's
    // on the linker search path.
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());

    // By default, Cargo will re-run a build script whenever
    // any file in the project changes. By specifying `memory.x`
    // here, we ensure the build script is only re-run when
    // `memory.x` is changed.
    println!("cargo:rerun-if-changed=memory.x");

    let store = env::var_os("CARGO_FEATURE_BLE_STORE").is_some();
    if (store
        || env::var_os("CARGO_FEATURE_BLE_ROOM").is_some()
        || env::var_os("CARGO_FEATURE_BLE_SERVICE").is_some())
        && env::var_os("CARGO_FEATURE_BLE_LARGE").is_some()
    {
        panic!("ble-large is a RAM-only profile");
    }
    let end = if store { "0xC4000" } else { "0xD4000" };
    println!("cargo:rustc-link-arg-bin=mcrs-solar-p1-ble=--defsym=__phone_store={end}");
    // RAK4631 and T096 ship S140 6.1.1.
    println!("cargo:rustc-link-arg-bin=mcrs-rak4631=--defsym=__application_origin=0x26000");
    println!("cargo:rustc-link-arg-bin=mcrs-heltec-t096=--defsym=__application_origin=0x26000");
    // Heltec's HT-n5262G BSP stores the hardware revision and license in this page.
    println!("cargo:rustc-link-arg-bin=mcrs-heltec-t096=--defsym=__littlefs_limit=0xF3000");
    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rustc-link-arg-bins=-Tdefmt.x");
}
