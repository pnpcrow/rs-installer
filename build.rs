fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=ui/assets/studio.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Keep one predictable language-neutral icon group. src/icons.rs can
        // replace just this group on an unsigned copy before payload/signing.
        winresource::WindowsResource::new()
            .set("ProductName", "RS Installer")
            .set("FileDescription", "RS Installer")
            .append_rc_content("LANGUAGE 0, 0\n1 ICON \"ui/assets/studio.ico\"")
            .compile()?;
    }
    Ok(())
}
