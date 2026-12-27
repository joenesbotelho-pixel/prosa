fn main() {
    println!("cargo:rerun-if-changed=assets/prosa.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/prosa.ico").set("ProductName", "Prosa").set("FileDescription", "Prosa").set_language(0x0416);
    r.compile().expect("ícone do executável");
}
