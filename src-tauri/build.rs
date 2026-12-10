fn main() {
    // macOS: build the Now Playing helper before Tauri checks bundle resources.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        mediaremote::build();
    }
    tauri_build::build()
}

/// Compiles the vendored mediaremote-adapter (see vendor/mediaremote-adapter/
/// VENDORED.md) into resources/mediaremote/, which tauri.macos.conf.json
/// bundles into the app. The "framework" is just a folder holding the dylib:
/// that's all the Perl script needs, and it survives being copied as a resource.
mod mediaremote {
    use std::{fs, path::Path, process::Command};

    pub fn build() {
        let vendor = Path::new("vendor/mediaremote-adapter");
        let out = Path::new("resources/mediaremote");
        let fw = out.join("MediaRemoteAdapter.framework");
        let dylib = fw.join("MediaRemoteAdapter");
        println!("cargo:rerun-if-changed=vendor/mediaremote-adapter");

        // Only touch files that actually changed: `tauri dev` restarts the app
        // whenever something under src-tauri is written (see .taurignore too).
        fs::create_dir_all(&fw).expect("create resources/mediaremote");
        copy_if_changed(&vendor.join("bin/mediaremote-adapter.pl"), &out.join("mediaremote-adapter.pl"));
        copy_if_changed(&vendor.join("LICENSE"), &out.join("LICENSE"));

        let mut sources = Vec::new();
        for dir in ["src/adapter", "src/private", "src/utility"] {
            for e in fs::read_dir(vendor.join(dir)).expect("read vendor sources") {
                let p = e.unwrap().path();
                if p.extension().is_some_and(|x| x == "m") {
                    sources.push(p);
                }
            }
        }

        let built = fs::metadata(&dylib).and_then(|m| m.modified()).ok();
        let newest_source = sources
            .iter()
            .chain([vendor.join("include/MediaRemoteAdapter.h")].iter())
            .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .max();
        if let (Some(b), Some(n)) = (built, newest_source) {
            if b >= n {
                return; // up to date
            }
        }

        let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("x86_64") => "x86_64",
            _ => "arm64",
        };
        let status = Command::new("clang")
            .args(["-arch", arch, "-dynamiclib", "-fobjc-arc", "-fvisibility=default", "-O2", "-w"])
            .arg("-I").arg(vendor.join("include"))
            .arg("-I").arg(vendor.join("src"))
            .args(&sources)
            .args(["-framework", "Foundation", "-framework", "AppKit", "-framework", "UniformTypeIdentifiers"])
            .args(["-install_name", "@rpath/MediaRemoteAdapter"])
            .arg("-o").arg(&dylib)
            .status()
            .expect("run clang (Xcode command line tools needed)");
        assert!(status.success(), "building MediaRemoteAdapter failed");

        // Ad-hoc sign so /usr/bin/perl may load it.
        let status = Command::new("codesign").args(["--force", "--sign", "-"]).arg(&dylib).status();
        assert!(status.map(|s| s.success()).unwrap_or(false), "codesign MediaRemoteAdapter failed");
    }

    fn copy_if_changed(from: &Path, to: &Path) {
        let new = fs::read(from).expect("read vendored file");
        if fs::read(to).ok().as_deref() != Some(&new[..]) {
            fs::write(to, new).expect("write resource");
        }
    }
}
