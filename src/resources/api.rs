use k8s_openapi::{
    api::{
        apps::v1::{Deployment, DeploymentSpec},
        core::v1::{
            Container, ContainerPort, EnvVar, EnvVarSource, PodSpec, PodTemplateSpec,
            SecretKeySelector, Service, ServicePort, ServiceSpec,
        },
    },
    apimachinery::pkg::{apis::meta::v1::LabelSelector, util::intstr::IntOrString},
};

use super::{
    API_IMAGE, Component, HTTP_PORT_NAME, LIVENESS, READINESS, TMP_VOLUME, admin,
    container_security_context, empty_dir, http_probe, memory, metadata, pod_metadata,
    pod_security_context, selector_labels, tmp_mount,
};
use crate::cluster::Cluster;

pub const PORT: i32 = 3333;
const ROOT_PATH: &str = "/api";
const USER: i64 = 1000;

pub(super) fn image(cluster: &Cluster<'_>) -> String {
    format!("{API_IMAGE}:{}", cluster.spec.version)
}

fn literal(name: &str, value: impl Into<String>) -> EnvVar {
    EnvVar {
        name: name.to_owned(),
        value: Some(value.into()),
        ..EnvVar::default()
    }
}

fn from_secret(name: &str, secret: &str, key: &str) -> EnvVar {
    EnvVar {
        name: name.to_owned(),
        value_from: Some(EnvVarSource {
            secret_key_ref: Some(SecretKeySelector {
                name: secret.to_owned(),
                key: key.to_owned(),
                optional: Some(false),
            }),
            ..EnvVarSource::default()
        }),
        ..EnvVar::default()
    }
}

pub(super) fn database_env(cluster: &Cluster<'_>) -> Vec<EnvVar> {
    let secret = cluster.spec.database.secret_ref.name.as_str();
    vec![
        from_secret("DATABASE_HOST", secret, "host"),
        from_secret("DATABASE_PORT", secret, "port"),
        from_secret("DATABASE_NAME", secret, "dbname"),
        from_secret("DATABASE_USER", secret, "user"),
        from_secret("DATABASE_PASSWORD", secret, "password"),
    ]
}

fn env(cluster: &Cluster<'_>) -> Vec<EnvVar> {
    let spec = cluster.spec;
    let mut env = database_env(cluster);
    env.extend([
        from_secret(
            "ADMIN_PASSWORD",
            &cluster.admin_secret_name(),
            admin::PASSWORD_KEY,
        ),
        literal("ADMIN_EMAIL", spec.admin.email.as_str()),
        literal("ADMIN_USERNAME", spec.admin.username.as_str()),
        literal("ALLOWED_ORIGINS", spec.api.allowed_origins.join(",")),
        literal("ENV", "production"),
        literal("LOG_FILTER", "info"),
        literal("LOG_JSON", "true"),
        literal("SERVER_PORT", PORT.to_string()),
        literal("SERVER_ROOT_PATH", ROOT_PATH),
        literal("WEBAPP_URL", spec.api.webapp_url.as_str()),
    ]);
    env
}

pub fn deployment(cluster: &Cluster<'_>) -> Deployment {
    let container = Container {
        name: "api".to_owned(),
        image: Some(image(cluster)),
        image_pull_policy: Some("IfNotPresent".to_owned()),
        env: Some(env(cluster)),
        ports: Some(vec![ContainerPort {
            name: Some(HTTP_PORT_NAME.to_owned()),
            container_port: PORT,
            ..ContainerPort::default()
        }]),
        liveness_probe: Some(http_probe(&format!("{ROOT_PATH}/health/live"), &LIVENESS)),
        readiness_probe: Some(http_probe(&format!("{ROOT_PATH}/health/ready"), &READINESS)),
        resources: Some(memory("128Mi", "512Mi")),
        security_context: Some(container_security_context()),
        volume_mounts: Some(vec![tmp_mount()]),
        ..Container::default()
    };

    Deployment {
        metadata: metadata(cluster, cluster.api_name(), Component::Api),
        spec: Some(DeploymentSpec {
            replicas: Some(cluster.spec.replicas),
            selector: LabelSelector {
                match_labels: Some(selector_labels(cluster, Component::Api)),
                ..LabelSelector::default()
            },
            template: PodTemplateSpec {
                metadata: Some(pod_metadata(cluster, Component::Api)),
                spec: Some(PodSpec {
                    automount_service_account_token: Some(false),
                    containers: vec![container],
                    security_context: Some(pod_security_context(USER)),
                    volumes: Some(vec![empty_dir(TMP_VOLUME)]),
                    ..PodSpec::default()
                }),
            },
            ..DeploymentSpec::default()
        }),
        status: None,
    }
}

pub fn service(cluster: &Cluster<'_>) -> Service {
    Service {
        metadata: metadata(cluster, cluster.api_name(), Component::Api),
        spec: Some(ServiceSpec {
            selector: Some(selector_labels(cluster, Component::Api)),
            ports: Some(vec![ServicePort {
                name: Some(HTTP_PORT_NAME.to_owned()),
                port: PORT,
                target_port: Some(IntOrString::String(HTTP_PORT_NAME.to_owned())),
                ..ServicePort::default()
            }]),
            ..ServiceSpec::default()
        }),
        status: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::fixtures;

    fn env_of(deployment: &Deployment) -> Vec<EnvVar> {
        let pod = deployment
            .spec
            .as_ref()
            .unwrap()
            .template
            .spec
            .as_ref()
            .unwrap();
        pod.containers[0].env.clone().unwrap()
    }

    fn value<'a>(env: &'a [EnvVar], name: &str) -> Option<&'a str> {
        env.iter().find(|var| var.name == name)?.value.as_deref()
    }

    fn secret_key<'a>(env: &'a [EnvVar], name: &str) -> (&'a str, &'a str) {
        let var = env.iter().find(|var| var.name == name).unwrap();
        let selector = var
            .value_from
            .as_ref()
            .unwrap()
            .secret_key_ref
            .as_ref()
            .unwrap();
        (selector.name.as_str(), selector.key.as_str())
    }

    #[test]
    fn the_deployment_follows_the_spec() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let deployment = deployment(&cluster);
        let spec = deployment.spec.as_ref().unwrap();
        let pod = spec.template.spec.as_ref().unwrap();
        let env = env_of(&deployment);

        assert_eq!(deployment.metadata.name.as_deref(), Some("main-api"));
        assert_eq!(spec.replicas, Some(2));
        assert_eq!(
            pod.containers[0].image.as_deref(),
            Some("ghcr.io/ferriskey/ferriskey-api:0.11.0")
        );
        assert_eq!(value(&env, "ADMIN_EMAIL"), Some("admin@example.com"));
        assert_eq!(value(&env, "ADMIN_USERNAME"), Some("root"));
        assert_eq!(value(&env, "WEBAPP_URL"), Some("https://iam.example.com"));
        assert_eq!(
            value(&env, "ALLOWED_ORIGINS"),
            Some("https://iam.example.com,https://console.example.com")
        );
    }

    #[test]
    fn credentials_only_come_from_secrets() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let env = env_of(&deployment(&cluster));

        assert_eq!(
            secret_key(&env, "DATABASE_PASSWORD"),
            ("pg-app", "password")
        );
        assert_eq!(secret_key(&env, "DATABASE_HOST"), ("pg-app", "host"));
        assert_eq!(
            secret_key(&env, "ADMIN_PASSWORD"),
            ("main-admin", "password")
        );
    }

    #[test]
    fn the_service_selects_the_pods_of_the_deployment() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let deployment = deployment(&cluster);
        let spec = deployment.spec.unwrap();
        let pod_labels = spec.template.metadata.unwrap().labels.unwrap();
        let selector = service(&cluster).spec.unwrap().selector.unwrap();

        assert_eq!(spec.selector.match_labels, Some(selector.clone()));
        assert!(
            selector
                .iter()
                .all(|(key, value)| pod_labels.get(key) == Some(value))
        );
    }

    #[test]
    fn two_clusters_in_one_namespace_never_share_pods() {
        let first = fixtures::resource("blue", "0.11.0");
        let second = fixtures::resource("green", "0.11.0");

        let selector = |resource| {
            let cluster = Cluster::try_from(resource).unwrap();
            service(&cluster).spec.unwrap().selector.unwrap()
        };

        assert_ne!(selector(&first), selector(&second));
    }
}
