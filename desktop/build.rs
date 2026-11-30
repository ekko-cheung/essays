fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/essays.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/essays.ico")
            .compile()
            .expect("embed Essays Windows icon");
    }
}
