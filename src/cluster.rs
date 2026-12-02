use std::fmt;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference;
use kube::{Resource, ResourceExt};
use thiserror::Error;

use crate::crd::{FerrisKeyCluster, FerrisKeyClusterSpec};

pub const MAX_NAME_LENGTH: usize = 40;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InvalidCluster {
    #[error("the name is longer than {MAX_NAME_LENGTH} characters")]
    NameTooLong,
    #[error("the name is not a DNS label")]
    NameNotDnsLabel,
    #[error("the resource has no namespace")]
    MissingNamespace,
    #[error("the resource has no uid")]
    MissingUid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterName(String);

impl ClusterName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClusterName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<&str> for ClusterName {
    type Error = InvalidCluster;

    fn try_from(name: &str) -> Result<Self, Self::Error> {
        if name.len() > MAX_NAME_LENGTH {
            return Err(InvalidCluster::NameTooLong);
        }
        if !is_dns_label(name) {
            return Err(InvalidCluster::NameNotDnsLabel);
        }
        Ok(Self(name.to_owned()))
    }
}

pub fn is_dns_label(name: &str) -> bool {
    let bytes = name.as_bytes();
    let is_edge = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes.first().is_some_and(is_edge)
        && bytes.last().is_some_and(is_edge)
        && bytes.iter().all(|byte| is_edge(byte) || *byte == b'-')
}

#[derive(Debug, Clone)]
pub struct Cluster<'a> {
    pub name: ClusterName,
    pub namespace: String,
    pub owner: OwnerReference,
    pub spec: &'a FerrisKeyClusterSpec,
}

impl<'a> TryFrom<&'a FerrisKeyCluster> for Cluster<'a> {
    type Error = InvalidCluster;

    fn try_from(resource: &'a FerrisKeyCluster) -> Result<Self, Self::Error> {
        Ok(Self {
            name: ClusterName::try_from(resource.name_any().as_str())?,
            namespace: resource
                .namespace()
                .ok_or(InvalidCluster::MissingNamespace)?,
            owner: resource
                .controller_owner_ref(&())
                .ok_or(InvalidCluster::MissingUid)?,
            spec: &resource.spec,
        })
    }
}

impl Cluster<'_> {
    pub fn api_name(&self) -> String {
        format!("{}-api", self.name)
    }

    pub fn webapp_name(&self) -> String {
        format!("{}-webapp", self.name)
    }

    pub fn admin_secret_name(&self) -> String {
        format!("{}-admin", self.name)
    }

    pub fn migration_job_name(&self) -> String {
        format!("{}-migrate-{:08x}", self.name, fnv1a_32(&self.spec.version))
    }
}

fn fnv1a_32(input: &str) -> u32 {
    const OFFSET_BASIS: u32 = 0x811c_9dc5;
    const PRIME: u32 = 0x0100_0193;
    input.bytes().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
pub mod fixtures {
    use kube::api::ObjectMeta;

    use crate::crd::{
        AdminSpec, ApiSpec, DatabaseSpec, FerrisKeyCluster, FerrisKeyClusterSpec, SecretRef,
    };

    pub fn resource(name: &str, version: &str) -> FerrisKeyCluster {
        FerrisKeyCluster {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                namespace: Some("iam".to_owned()),
                uid: Some("7c1b5f4e-0000-4000-8000-000000000001".to_owned()),
                generation: Some(1),
                ..ObjectMeta::default()
            },
            spec: FerrisKeyClusterSpec {
                version: version.to_owned(),
                replicas: 2,
                database: DatabaseSpec {
                    secret_ref: SecretRef {
                        name: "pg-app".to_owned(),
                    },
                },
                api: ApiSpec {
                    api_url: "https://iam.example.com/api".to_owned(),
                    webapp_url: "https://iam.example.com".to_owned(),
                    allowed_origins: vec![
                        "https://iam.example.com".to_owned(),
                        "https://console.example.com".to_owned(),
                    ],
                },
                admin: AdminSpec {
                    email: "admin@example.com".to_owned(),
                    username: "root".to_owned(),
                },
            },
            status: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_resource_without_namespace_or_uid_is_refused() {
        let mut resource = fixtures::resource("main", "0.11.0");
        resource.metadata.namespace = None;
        assert_eq!(
            Cluster::try_from(&resource).unwrap_err(),
            InvalidCluster::MissingNamespace
        );

        let mut resource = fixtures::resource("main", "0.11.0");
        resource.metadata.uid = None;
        assert_eq!(
            Cluster::try_from(&resource).unwrap_err(),
            InvalidCluster::MissingUid
        );
    }

    #[test]
    fn every_child_is_controlled_by_the_cluster() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        assert_eq!(cluster.owner.kind, "FerrisKeyCluster");
        assert_eq!(cluster.owner.name, "main");
        assert_eq!(cluster.owner.controller, Some(true));
    }

    #[test]
    fn a_new_version_gets_a_new_migration_job() {
        let before = fixtures::resource("main", "0.11.0");
        let after = fixtures::resource("main", "0.12.0");

        assert_ne!(
            Cluster::try_from(&before).unwrap().migration_job_name(),
            Cluster::try_from(&after).unwrap().migration_job_name()
        );
    }

    proptest! {
        #[test]
        fn an_accepted_name_yields_dns_label_children(name in "[a-z0-9-]{0,45}", version in ".{0,80}") {
            let resource = fixtures::resource(&name, &version);
            if let Ok(cluster) = Cluster::try_from(&resource) {
                for child in [
                    cluster.api_name(),
                    cluster.webapp_name(),
                    cluster.admin_secret_name(),
                    cluster.migration_job_name(),
                ] {
                    prop_assert!(is_dns_label(&child), "{child:?} is not a DNS label");
                }
            }
        }

        #[test]
        fn a_name_that_is_not_a_short_dns_label_is_refused(name in ".{0,80}") {
            let accepted = ClusterName::try_from(name.as_str()).is_ok();
            prop_assert_eq!(accepted, is_dns_label(&name) && name.len() <= MAX_NAME_LENGTH);
        }
    }
}
