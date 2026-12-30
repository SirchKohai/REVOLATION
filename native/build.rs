//! Icône et version de l'exécutable. `revolation_res.o` se régénère depuis `native/assets` avec :
//! python -m ziglang rc /:output-format coff /:target x64 /fo revolation_res.o revolation.rc
fn main() {
    println!("cargo:rerun-if-changed=assets/revolation_res.o");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.starts_with("x86_64") && target.contains("windows") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins={dir}/assets/revolation_res.o");
        // Les moteurs ouvrent leurs fils avec la pile annoncée par l'exécutable ; celle par défaut (1 Mo) est trop
        // petite pour les compilateurs de RPCS3, prévus pour 8 Mo.
        println!("cargo:rustc-link-arg=--stack=8388608");
    }
}
