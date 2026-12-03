//! The note editor as its own program, for Linux: CopyThat itself then
//! never links WebKitGTK, so it starts even where WebKitGTK is not
//! installed (only the editor needs it). On Windows and macOS CopyThat runs
//! the editor from its own executable (`copythat --note ...`) instead, so
//! those builds stay a single file; this program is not shipped there.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match copythat::editor::EditorArgs::parse(&args) {
        Some(parsed) => copythat::editor::main_entry(parsed),
        None => {
            eprintln!("copythat-note-editor is started by CopyThat to edit a note.");
            std::process::exit(2);
        }
    }
}
