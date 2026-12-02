use k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition;
use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(CustomResource, Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[kube(
    group = "ferriskey.rs",
    version = "v1alpha1",
    kind = "FerrisKeyCluster",
    plural = "ferriskeyclusters",
    namespaced,
    shortname = "fkc",
    status = "FerrisKeyClusterStatus",
    printcolumn = r#"{"name":"Version","type":"string","jsonPath":".spec.version"}"#,
    printcolumn = r#"{"name":"Replicas","type":"integer","jsonPath":".spec.replicas"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason"}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct FerrisKeyClusterSpec {
    /// Tag of the FerrisKey API and webapp images.
    pub version: String,
    /// Number of API pods and of webapp pods.
    #[serde(default = "default_replicas")]
    #[schemars(range(min = 0))]
    pub replicas: i32,
    pub database: DatabaseSpec,
    pub api: ApiSpec,
    pub admin: AdminSpec,
}

fn default_replicas() -> i32 {
    1
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseSpec {
    /// Secret in the cluster's namespace holding the PostgreSQL connection under the keys host, port, dbname, user and password.
    pub secret_ref: SecretRef,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SecretRef {
    pub name: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiSpec {
    /// Public URL of the API as browsers reach it, including the /api path.
    pub api_url: String,
    /// Public URL of the webapp.
    pub webapp_url: String,
    /// Origins allowed to call the API from a browser on every route.
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminSpec {
    /// Email of the administrator created at first start.
    pub email: String,
    /// Username of the administrator created at first start.
    #[serde(default = "default_admin_username")]
    pub username: String,
}

fn default_admin_username() -> String {
    "admin".to_owned()
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FerrisKeyClusterStatus {
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// Version whose database migrations completed.
    pub migrated_version: Option<String>,
}
