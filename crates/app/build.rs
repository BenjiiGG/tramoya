//! Icono y datos de versión del ejecutable de Windows.

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../packaging/icon/tramoya.ico");
        println!("cargo:rerun-if-changed=tramoya.rc");
        embed_resource::compile("tramoya.rc", embed_resource::NONE).manifest_optional().expect("recursos de Windows");
    }
}
