//! Gives the Windows program its icon and name.

fn main() {
    println!("cargo:rerun-if-changed=assets/logo/vibelens.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/logo/vibelens.ico")
        .set("ProductName", "VibeLens")
        .set("FileDescription", "VibeLens")
        .compile()
        .expect("the icon could not be added");
}
