fn main() {
    #[cfg(target_os = "windows")]
    {
        let manifest = std::path::Path::new("miqat-diag.exe.manifest");
        if manifest.exists() {
            println!("cargo:rerun-if-changed=miqat-diag.exe.manifest");
            println!(
                "cargo:rustc-link-arg-bin=miqat-diag=/MANIFEST:EMBED"
            );
            println!(
                "cargo:rustc-link-arg-bin=miqat-diag=/MANIFESTINPUT:{}",
                manifest.display()
            );
        }
    }
}
