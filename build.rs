fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.compile().expect("failed to compile Windows icon resource");
        println!("cargo:rustc-link-arg-bin=miqat-diag=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    }
}
