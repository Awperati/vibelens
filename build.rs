//! Gives the Windows program its icon and name.

fn main() {
    println!("cargo:rerun-if-changed=assets/logo/vibelens.ico");
    // Windows gives a program 1 MB to keep track of nested things in, others 8. Code can be deeply nested.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/logo/vibelens.ico")
        .set("ProductName", "VibeLens")
        .set("FileDescription", "VibeLens")
        .compile()
        .expect("the icon could not be added");
}
