use std::collections::BTreeMap;

use k8s_openapi::{
    api::{
        apps::v1::{Deployment, DeploymentSpec},
        core::v1::{
            ConfigMap, ConfigMapVolumeSource, Container, ContainerPort, EnvVar, KeyToPath, PodSpec,
            PodTemplateSpec, Service, ServicePort, ServiceSpec, Volume, VolumeMount,
        },
    },
    apimachinery::pkg::{apis::meta::v1::LabelSelector, util::intstr::IntOrString},
};
use serde_json::json;

use super::{
    Component, HTTP_PORT_NAME, LIVENESS, READINESS, TMP_VOLUME, WEBAPP_IMAGE,
    container_security_context, empty_dir, http_probe, memory, metadata, pod_metadata,
    pod_security_context, selector_labels, tmp_mount,
};
use crate::cluster::Cluster;

pub const PORT: i32 = 80;
const USER: i64 = 101;
const CONFIG_KEY: &str = "config.json";
const CONFIG_VOLUME: &str = "config";
const NGINX_CONF_VOLUME: &str = "nginx-conf";
const NGINX_CONF_DIR: &str = "/etc/nginx/conf.d";
const NGINX_CONF_SEED_DIR: &str = "/conf.d";

fn image(cluster: &Cluster<'_>) -> String {
    format!("{WEBAPP_IMAGE}:{}", cluster.spec.version)
}

pub fn config_map(cluster: &Cluster<'_>) -> ConfigMap {
    let config = json!({ "api_url": cluster.spec.api.api_url });
    ConfigMap {
        metadata: metadata(cluster, cluster.webapp_name(), Component::Webapp),
        data: Some(BTreeMap::from([(
            CONFIG_KEY.to_owned(),
            config.to_string(),
        )])),
        ..ConfigMap::default()
    }
}

fn mount(volume: &str, path: &str) -> VolumeMount {
    VolumeMount {
        name: volume.to_owned(),
        mount_path: path.to_owned(),
        ..VolumeMount::default()
    }
}

fn nginx_conf_seeder(cluster: &Cluster<'_>) -> Container {
    Container {
        name: "seed-nginx".to_owned(),
        image: Some(image(cluster)),
        image_pull_policy: Some("IfNotPresent".to_owned()),
        command: Some(vec![
            "sh".to_owned(),
            "-c".to_owned(),
            format!("cp -R {NGINX_CONF_DIR}/. {NGINX_CONF_SEED_DIR}/"),
        ]),
        resources: Some(memory("32Mi", "64Mi")),
        security_context: Some(container_security_context()),
        volume_mounts: Some(vec![mount(NGINX_CONF_VOLUME, NGINX_CONF_SEED_DIR)]),
        ..Container::default()
    }
}

fn container(cluster: &Cluster<'_>) -> Container {
    Container {
        name: "webapp".to_owned(),
        image: Some(image(cluster)),
        image_pull_policy: Some("IfNotPresent".to_owned()),
        env: Some(vec![EnvVar {
            name: "API_URL".to_owned(),
            value: Some(cluster.spec.api.api_url.clone()),
            ..EnvVar::default()
        }]),
        ports: Some(vec![ContainerPort {
            name: Some(HTTP_PORT_NAME.to_owned()),
            container_port: PORT,
            ..ContainerPort::default()
        }]),
        liveness_probe: Some(http_probe("/", &LIVENESS)),
        readiness_probe: Some(http_probe("/", &READINESS)),
        resources: Some(memory("32Mi", "64Mi")),
        security_context: Some(container_security_context()),
        volume_mounts: Some(vec![
            tmp_mount(),
            mount(NGINX_CONF_VOLUME, NGINX_CONF_DIR),
            VolumeMount {
                sub_path: Some(CONFIG_KEY.to_owned()),
                read_only: Some(true),
                ..mount(CONFIG_VOLUME, "/usr/share/nginx/html/config.json")
            },
        ]),
        ..Container::default()
    }
}

fn config_volume(cluster: &Cluster<'_>) -> Volume {
    Volume {
        name: CONFIG_VOLUME.to_owned(),
        config_map: Some(ConfigMapVolumeSource {
            name: cluster.webapp_name(),
            items: Some(vec![KeyToPath {
                key: CONFIG_KEY.to_owned(),
                path: CONFIG_KEY.to_owned(),
                ..KeyToPath::default()
            }]),
            ..ConfigMapVolumeSource::default()
        }),
        ..Volume::default()
    }
}

pub fn deployment(cluster: &Cluster<'_>) -> Deployment {
    Deployment {
        metadata: metadata(cluster, cluster.webapp_name(), Component::Webapp),
        spec: Some(DeploymentSpec {
            replicas: Some(cluster.spec.replicas),
            selector: LabelSelector {
                match_labels: Some(selector_labels(cluster, Component::Webapp)),
                ..LabelSelector::default()
            },
            template: PodTemplateSpec {
                metadata: Some(pod_metadata(cluster, Component::Webapp)),
                spec: Some(PodSpec {
                    automount_service_account_token: Some(false),
                    init_containers: Some(vec![nginx_conf_seeder(cluster)]),
                    containers: vec![container(cluster)],
                    security_context: Some(pod_security_context(USER)),
                    volumes: Some(vec![
                        empty_dir(TMP_VOLUME),
                        empty_dir(NGINX_CONF_VOLUME),
                        config_volume(cluster),
                    ]),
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
        metadata: metadata(cluster, cluster.webapp_name(), Component::Webapp),
        spec: Some(ServiceSpec {
            selector: Some(selector_labels(cluster, Component::Webapp)),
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
    use serde_json::Value;

    use super::*;
    use crate::cluster::fixtures;

    #[test]
    fn the_webapp_is_told_where_the_api_is() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let data = config_map(&cluster).data.unwrap();
        let config: Value = serde_json::from_str(&data[CONFIG_KEY]).unwrap();

        assert_eq!(config["api_url"], "https://iam.example.com/api");
    }

    #[test]
    fn the_deployment_mounts_the_config_map_it_is_shipped_with() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let config_map_name = config_map(&cluster).metadata.name.unwrap();
        let pod = deployment(&cluster).spec.unwrap().template.spec.unwrap();
        let mounted = pod
            .volumes
            .unwrap()
            .into_iter()
            .find_map(|volume| volume.config_map)
            .unwrap();

        assert_eq!(mounted.name, config_map_name);
        assert_eq!(
            pod.containers[0].image.as_deref(),
            Some("ghcr.io/ferriskey/ferriskey-webapp:0.11.0")
        );
    }

    #[test]
    fn the_service_selects_the_pods_of_the_deployment() {
        let resource = fixtures::resource("main", "0.11.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let selector = service(&cluster).spec.unwrap().selector;

        assert_eq!(
            deployment(&cluster).spec.unwrap().selector.match_labels,
            selector
        );
        assert_ne!(
            selector,
            super::super::api::service(&cluster).spec.unwrap().selector
        );
    }
}
