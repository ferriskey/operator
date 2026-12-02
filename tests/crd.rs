use std::{fs, path::Path};

use ferriskey_operator::crd::FerrisKeyCluster;
use k8s_openapi::apiextensions_apiserver::pkg::apis::apiextensions::v1::CustomResourceDefinitionSpec;
use kube::CustomResourceExt;

const CHART: &str = "charts/ferriskey-operator";

fn chart_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(CHART)
        .join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn the_chart_ships_the_crd_generated_from_the_code() {
    let shipped: CustomResourceDefinitionSpec =
        serde_saphyr::from_str(&chart_file("files/crd-spec.yaml")).unwrap();

    assert_eq!(
        shipped,
        FerrisKeyCluster::crd().spec,
        "run `cargo run --example crdgen`"
    );
}

#[test]
fn the_chart_names_the_crd_as_the_code_does() {
    let crd = FerrisKeyCluster::crd();
    let name = crd.metadata.name.unwrap();

    assert!(chart_file("templates/crd.yaml").contains(&format!("name: {name}\n")));
}
