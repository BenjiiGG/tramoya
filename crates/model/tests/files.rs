//! El esquema publicado y los ejemplos no pueden quedarse atrás del código.

use std::fs;
use std::path::{Path, PathBuf};

use tramoya_model::DeviceKind;
use tramoya_model::exchange::{self, Device, DeviceLookup};

fn root(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

struct OneOfEach(Vec<Device>);

impl DeviceLookup for OneOfEach {
    fn devices(&self, _: DeviceKind) -> &[Device] {
        &self.0
    }
}

/// Para actualizarlo: `ACTUALIZAR=1 cargo test -p tramoya-model --test files`
#[test]
fn published_schema_is_current() {
    let path = root("schemas/escenas-v1.schema.json");
    let current = serde_json::to_string_pretty(&exchange::json_schema()).unwrap() + "\n";
    if std::env::var_os("ACTUALIZAR").is_some() {
        fs::write(&path, &current).unwrap();
    }
    let published = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    assert!(published == current, "schemas/ no coincide con el código: vuelve a generarlo con ACTUALIZAR=1");
}

#[test]
fn examples_import_without_errors() {
    let devices = OneOfEach(vec![Device { id: "d1".into(), name: "Dispositivo".into() }]);
    let mut count = 0;
    for entry in fs::read_dir(root("examples/escenas")).unwrap() {
        let path = entry.unwrap().path();
        let json = fs::read_to_string(&path).unwrap();
        let plan = exchange::plan_import(&json, &devices).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(plan.errors.is_empty(), "{}: {:?}", path.display(), plan.errors);
        assert!(!plan.scenes.is_empty());
        count += 1;
    }
    assert!(count >= 3);
}
