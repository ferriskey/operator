use std::{fs, path::Path};

use ferriskey_operator::crd::FerrisKeyCluster;
use kube::CustomResourceExt;

const OUTPUT: &str = "charts/ferriskey-operator/files/crd-spec.yaml";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(OUTPUT);
    fs::write(
        &path,
        serde_saphyr::to_string(&FerrisKeyCluster::crd().spec)?,
    )?;
    println!("wrote {}", path.display());
    Ok(())
}
