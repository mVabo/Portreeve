//! Puts the icon into the Windows executable. Nothing happens for other targets.
//! GPUI embeds the application manifest itself, so the resource file has none.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/portreeve.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    embed_resource::compile(
        "assets/portreeve.rc",
        embed_resource::ParamsIncludeDirs(["assets"]),
    )
    .manifest_required()
    .unwrap();
}
