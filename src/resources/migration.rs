use k8s_openapi::api::{
    batch::v1::{Job, JobSpec},
    core::v1::{Container, EnvVar, PodSpec, PodTemplateSpec},
};

use super::{
    Component, TMP_VOLUME, api, container_security_context, empty_dir, memory, metadata,
    pod_metadata, pod_security_context, tmp_mount,
};
use crate::cluster::Cluster;

const USER: i64 = 1000;
const MIGRATIONS_DIR: &str = "/usr/local/src/ferriskey/migrations";
const DATABASE_URL: &str = "postgresql://$(DATABASE_USER):$(DATABASE_PASSWORD)@$(DATABASE_HOST):$(DATABASE_PORT)/$(DATABASE_NAME)";
const RETRIES: i32 = 3;
const KEPT_AFTER_COMPLETION_SECONDS: i32 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationPhase {
    Running,
    Succeeded,
    Failed,
}

impl MigrationPhase {
    pub fn of(job: &Job) -> Self {
        let Some(status) = job.status.as_ref() else {
            return Self::Running;
        };
        let has = |kind: &str| {
            status
                .conditions
                .iter()
                .flatten()
                .any(|condition| condition.type_ == kind && condition.status == "True")
        };
        if has("Complete") {
            Self::Succeeded
        } else if has("Failed") {
            Self::Failed
        } else {
            Self::Running
        }
    }
}

pub fn job(cluster: &Cluster<'_>) -> Job {
    let mut env = api::database_env(cluster);
    env.push(EnvVar {
        name: "DATABASE_URL".to_owned(),
        value: Some(DATABASE_URL.to_owned()),
        ..EnvVar::default()
    });

    let container = Container {
        name: "migrate".to_owned(),
        image: Some(api::image(cluster)),
        image_pull_policy: Some("IfNotPresent".to_owned()),
        command: Some(vec!["sqlx".to_owned()]),
        args: Some(vec![
            "migrate".to_owned(),
            "run".to_owned(),
            "--source".to_owned(),
            MIGRATIONS_DIR.to_owned(),
        ]),
        env: Some(env),
        resources: Some(memory("128Mi", "512Mi")),
        security_context: Some(container_security_context()),
        volume_mounts: Some(vec![tmp_mount()]),
        ..Container::default()
    };

    Job {
        metadata: metadata(cluster, cluster.migration_job_name(), Component::Migration),
        spec: Some(JobSpec {
            backoff_limit: Some(RETRIES),
            ttl_seconds_after_finished: Some(KEPT_AFTER_COMPLETION_SECONDS),
            template: PodTemplateSpec {
                metadata: Some(pod_metadata(cluster, Component::Migration)),
                spec: Some(PodSpec {
                    automount_service_account_token: Some(false),
                    restart_policy: Some("Never".to_owned()),
                    containers: vec![container],
                    security_context: Some(pod_security_context(USER)),
                    volumes: Some(vec![empty_dir(TMP_VOLUME)]),
                    ..PodSpec::default()
                }),
            },
            ..JobSpec::default()
        }),
        status: None,
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::api::batch::v1::{JobCondition, JobStatus};

    use super::*;
    use crate::cluster::fixtures;

    fn job_with(conditions: &[(&str, &str)]) -> Job {
        Job {
            status: Some(JobStatus {
                conditions: Some(
                    conditions
                        .iter()
                        .map(|(kind, status)| JobCondition {
                            type_: (*kind).to_owned(),
                            status: (*status).to_owned(),
                            ..JobCondition::default()
                        })
                        .collect(),
                ),
                ..JobStatus::default()
            }),
            ..Job::default()
        }
    }

    #[test]
    fn a_job_is_running_until_it_reports_an_outcome() {
        assert_eq!(MigrationPhase::of(&Job::default()), MigrationPhase::Running);
        assert_eq!(MigrationPhase::of(&job_with(&[])), MigrationPhase::Running);
        assert_eq!(
            MigrationPhase::of(&job_with(&[("Complete", "False"), ("Failed", "False")])),
            MigrationPhase::Running
        );
    }

    #[test]
    fn a_job_reports_its_outcome_through_its_conditions() {
        assert_eq!(
            MigrationPhase::of(&job_with(&[("Complete", "True")])),
            MigrationPhase::Succeeded
        );
        assert_eq!(
            MigrationPhase::of(&job_with(&[("Failed", "True")])),
            MigrationPhase::Failed
        );
    }

    #[test]
    fn the_job_migrates_with_the_image_of_the_requested_version() {
        let resource = fixtures::resource("main", "0.12.0");
        let cluster = Cluster::try_from(&resource).unwrap();

        let pod = job(&cluster).spec.unwrap().template.spec.unwrap();
        let container = &pod.containers[0];

        assert_eq!(
            container.image.as_deref(),
            Some("ghcr.io/ferriskey/ferriskey-api:0.12.0")
        );
        assert_eq!(container.command, Some(vec!["sqlx".to_owned()]));
        assert_eq!(pod.restart_policy.as_deref(), Some("Never"));
    }
}
