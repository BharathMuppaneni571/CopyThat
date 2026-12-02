//! Embeds the CopyThat icon into the exe (Explorer, shortcuts, taskbar pins).
//! Uses rc.exe from the Windows SDK (MSVC) or windres (GNU) via embed-resource.
//! On non-Windows platforms this is a no-op.

fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/copythat.rc");
        println!("cargo:rerun-if-changed=assets/copythat.ico");
        if let Err(e) = embed_resource::compile("assets/copythat.rc", embed_resource::NONE)
            .manifest_optional()
        {
            println!("cargo:warning=exe icon not embedded: {e}");
        }
    }
}
