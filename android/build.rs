
fn main() {
    // the pages, with their Spanish and Catalan (translations/<lang>/LC_MESSAGES/*.po) in them
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("translations"))
        // the .po files' words, whichever page they're on
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("the screens");
    // Skia (Slint's renderer) is C++: linked to the NDK's libc++, which goes in the APK too
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=c++_shared");
        // MilkDrop: projectM, built for this ABI by build.sh
        if let Ok(dir) = std::env::var("PROJECTM_DIR") {
            println!("cargo:rerun-if-env-changed=PROJECTM_DIR");
            println!("cargo:rustc-link-search=native={dir}/lib");
            println!("cargo:rustc-link-lib=static=projectM-4-playlist");
            println!("cargo:rustc-link-lib=static=projectM-4");
            println!("cargo:rustc-link-lib=GLESv3");
            println!("cargo:rustc-link-lib=EGL");
        }
    }
}
