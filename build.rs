//! Embeds the ClipSnip icon into the exe (Explorer, shortcuts, taskbar pins).
//! Uses rc.exe from the Windows SDK (MSVC) or windres (GNU) via embed-resource.

fn main() {
    println!("cargo:rerun-if-changed=assets/clipsnip.rc");
    println!("cargo:rerun-if-changed=assets/clipsnip.ico");
    if let Err(e) =
        embed_resource::compile("assets/clipsnip.rc", embed_resource::NONE).manifest_optional()
    {
        // Never fail the build over the icon; the app sets its window and tray
        // icons at runtime anyway.
        println!("cargo:warning=exe icon not embedded: {e}");
    }
}
