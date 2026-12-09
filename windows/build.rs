// Embeds the Windows resources: the app icon (Explorer, Start, Task Manager), version info
// (taken from Cargo.toml, which the release workflow sets from the tag) and the manifest.
fn main() {
    println!("cargo:rerun-if-changed=menustats.manifest");
    println!("cargo:rerun-if-changed=assets/menustats.ico");
    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon("assets/menustats.ico")
        .set_manifest_file("menustats.manifest")
        .set("FileDescription", "MenuStats")
        .set("ProductName", "MenuStats")
        .set("OriginalFilename", "MenuStats.exe")
        .set("LegalCopyright", "MIT License");
    resources.compile().expect("embed the icon, version info and manifest");
}
