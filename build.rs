fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rustc-link-arg-bin=miqat-diag=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    }
}
