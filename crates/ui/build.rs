fn main() {
    println!("cargo:rerun-if-env-changed=KUZUKEY_SIGN");
    println!("cargo:rerun-if-changed=build.rs");
    // uiAccess の exe は、署名して Program Files に置かないと起動できない。署名するビルドにだけ付ける
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && std::env::var("KUZUKEY_SIGN").as_deref() == Ok("1")
    {
        println!("cargo:rustc-link-arg-bin=ui=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=ui=/MANIFESTUAC:level='asInvoker' uiAccess='true'");
    }
}
