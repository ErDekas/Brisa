// Mete assets/brisa.ico y los datos de versión dentro del .exe (el icono que ve el Explorador).
fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/brisa.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/brisa.ico");
        res.set("FileDescription", "Brisa");
        res.set("ProductName", "Brisa");
        if let Err(e) = res.compile() {
            // Sin el icono el programa funciona igual: avisamos pero no rompemos la compilación.
            println!("cargo:warning=no se pudo incrustar el icono: {e}");
        }
    }
}