use std::collections::BTreeMap;

use k8s_openapi::{
    api::core::v1::{
        Capabilities, EmptyDirVolumeSource, HTTPGetAction, PodSecurityContext, Probe,
        ResourceRequirements, SeccompProfile, SecurityContext, Volume, VolumeMount,
    },
    apimachinery::pkg::{api::resource::Quantity, util::intstr::IntOrString},
};
use kube::api::ObjectMeta;

use crate::cluster::Cluster;

pub mod admin;
pub mod api;
pub mod migration;
pub mod webapp;

pub const MANAGER: &str = "ferriskey-operator";
pub const MANAGED_BY_LABEL: &str = "app.kubernetes.io/managed-by";

const API_IMAGE: &str = "ghcr.io/ferriskey/ferriskey-api";
const WEBAPP_IMAGE: &str = "ghcr.io/ferriskey/ferriskey-webapp";
const HTTP_PORT_NAME: &str = "http";
const TMP_VOLUME: &str = "tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Api,
    Webapp,
    Migration,
    Admin,
}

impl Component {
    fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Webapp => "webapp",
            Self::Migration => "migration",
            Self::Admin => "admin",
        }
    }
}

fn selector_labels(cluster: &Cluster<'_>, component: Component) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("app.kubernetes.io/name".to_owned(), "ferriskey".to_owned()),
        (
            "app.kubernetes.io/instance".to_owned(),
            cluster.name.as_str().to_owned(),
        ),
        (
            "app.kubernetes.io/component".to_owned(),
            component.as_str().to_owned(),
        ),
    ])
}

fn labels(cluster: &Cluster<'_>, component: Component) -> BTreeMap<String, String> {
    let mut labels = selector_labels(cluster, component);
    labels.insert(MANAGED_BY_LABEL.to_owned(), MANAGER.to_owned());
    labels
}

fn metadata(cluster: &Cluster<'_>, name: String, component: Component) -> ObjectMeta {
    ObjectMeta {
        name: Some(name),
        namespace: Some(cluster.namespace.clone()),
        labels: Some(labels(cluster, component)),
        owner_references: Some(vec![cluster.owner.clone()]),
        ..ObjectMeta::default()
    }
}

fn pod_metadata(cluster: &Cluster<'_>, component: Component) -> ObjectMeta {
    ObjectMeta {
        labels: Some(labels(cluster, component)),
        ..ObjectMeta::default()
    }
}

fn pod_security_context(user: i64) -> PodSecurityContext {
    PodSecurityContext {
        run_as_non_root: Some(true),
        run_as_user: Some(user),
        run_as_group: Some(user),
        fs_group: Some(user),
        seccomp_profile: Some(SeccompProfile {
            type_: "RuntimeDefault".to_owned(),
            ..SeccompProfile::default()
        }),
        ..PodSecurityContext::default()
    }
}

fn container_security_context() -> SecurityContext {
    SecurityContext {
        allow_privilege_escalation: Some(false),
        privileged: Some(false),
        read_only_root_filesystem: Some(true),
        capabilities: Some(Capabilities {
            drop: Some(vec!["ALL".to_owned()]),
            ..Capabilities::default()
        }),
        ..SecurityContext::default()
    }
}

fn memory(request: &str, limit: &str) -> ResourceRequirements {
    let quantity =
        |value: &str| BTreeMap::from([("memory".to_owned(), Quantity(value.to_owned()))]);
    ResourceRequirements {
        requests: Some(quantity(request)),
        limits: Some(quantity(limit)),
        ..ResourceRequirements::default()
    }
}

fn empty_dir(name: &str) -> Volume {
    Volume {
        name: name.to_owned(),
        empty_dir: Some(EmptyDirVolumeSource::default()),
        ..Volume::default()
    }
}

fn tmp_mount() -> VolumeMount {
    VolumeMount {
        name: TMP_VOLUME.to_owned(),
        mount_path: "/tmp".to_owned(),
        ..VolumeMount::default()
    }
}

struct ProbeTiming {
    initial_delay_seconds: i32,
    period_seconds: i32,
    timeout_seconds: i32,
}

const LIVENESS: ProbeTiming = ProbeTiming {
    initial_delay_seconds: 30,
    period_seconds: 10,
    timeout_seconds: 5,
};

const READINESS: ProbeTiming = ProbeTiming {
    initial_delay_seconds: 5,
    period_seconds: 5,
    timeout_seconds: 3,
};

fn http_probe(path: &str, timing: &ProbeTiming) -> Probe {
    Probe {
        http_get: Some(HTTPGetAction {
            path: Some(path.to_owned()),
            port: IntOrString::String(HTTP_PORT_NAME.to_owned()),
            ..HTTPGetAction::default()
        }),
        initial_delay_seconds: Some(timing.initial_delay_seconds),
        period_seconds: Some(timing.period_seconds),
        timeout_seconds: Some(timing.timeout_seconds),
        failure_threshold: Some(3),
        ..Probe::default()
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::core::v1::PodSpec;

    use super::*;
    use crate::cluster::fixtures;

    fn assert_restricted(pod: &PodSpec) {
        let pod_context = pod.security_context.as_ref().unwrap();
        assert_eq!(pod_context.run_as_non_root, Some(true));
        assert_eq!(
            pod_context.seccomp_profile.as_ref().unwrap().type_,
            "RuntimeDefault"
        );
        let init = pod.init_containers.iter().flatten();
        for container in pod.containers.iter().chain(init) {
            let context = container.security_context.as_ref().unwrap();
            assert_eq!(context.allow_privilege_escalation, Some(false));
            assert_eq!(context.read_only_root_filesystem, Some(true));
            assert_eq!(
                context.capabilities.as_ref().unwrap().drop,
                Some(vec!["ALL".to_owned()])
            );
            let resources = container.resources.as_ref().unwrap();
            assert!(resources.requests.as_ref().unwrap().contains_key("memory"));
            assert!(resources.limits.as_ref().unwrap().contains_key("memory"));
        }
    }

    #[test]
    fn every_pod_runs_restricted_with_memory_bounds() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let api = api::deployment(&cluster)
            .spec
            .unwrap()
            .template
            .spec
            .unwrap();
        let webapp = webapp::deployment(&cluster)
            .spec
            .unwrap()
            .template
            .spec
            .unwrap();
        let migration = migration::job(&cluster)
            .spec
            .unwrap()
            .template
            .spec
            .unwrap();

        for pod in [&api, &webapp, &migration] {
            assert_restricted(pod);
        }
    }

    #[test]
    fn every_child_is_owned_and_labelled_as_managed() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();
        let password = admin::AdminPassword::generate(&mut rand::rng());

        let children = [
            api::deployment(&cluster).metadata,
            api::service(&cluster).metadata,
            webapp::deployment(&cluster).metadata,
            webapp::service(&cluster).metadata,
            webapp::config_map(&cluster).metadata,
            migration::job(&cluster).metadata,
            admin::secret(&cluster, &password).metadata,
        ];

        for child in children {
            assert_eq!(child.namespace.as_deref(), Some("iam"));
            assert_eq!(child.owner_references, Some(vec![cluster.owner.clone()]));
            assert_eq!(
                child
                    .labels
                    .unwrap()
                    .get(MANAGED_BY_LABEL)
                    .map(String::as_str),
                Some(MANAGER)
            );
        }
    }
}
