// Incrusta el ícono, la versión del paquete y el manifiesto de DPI/controles comunes en el ejecutable.
fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let macros = [
        format!("VER_MAJOR={}", env!("CARGO_PKG_VERSION_MAJOR")),
        format!("VER_MINOR={}", env!("CARGO_PKG_VERSION_MINOR")),
        format!("VER_PATCH={}", env!("CARGO_PKG_VERSION_PATCH")),
    ];
    embed_resource::compile("app.rc", &macros)
        .manifest_required()
        .unwrap();
}
