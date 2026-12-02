use k8s_openapi::{
    api::apps::v1::Deployment,
    apimachinery::pkg::apis::meta::v1::{Condition, Time},
};

use crate::cluster::InvalidCluster;

pub const READY: &str = "Ready";

#[derive(Debug, PartialEq, Eq)]
pub enum Readiness {
    Invalid(InvalidCluster),
    Migrating,
    MigrationFailed,
    Progressing,
    Available,
}

impl Readiness {
    pub fn of_deployments(deployments: &[&Deployment]) -> Self {
        if deployments
            .iter()
            .all(|deployment| is_rolled_out(deployment))
        {
            Self::Available
        } else {
            Self::Progressing
        }
    }

    fn status(&self) -> &'static str {
        match self {
            Self::Available => "True",
            _ => "False",
        }
    }

    fn reason(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "InvalidCluster",
            Self::Migrating => "Migrating",
            Self::MigrationFailed => "MigrationFailed",
            Self::Progressing => "Progressing",
            Self::Available => "Available",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Invalid(cause) => cause.to_string(),
            Self::Migrating => "database migrations are running".to_owned(),
            Self::MigrationFailed => "the database migration job failed".to_owned(),
            Self::Progressing => "waiting for the api and webapp pods".to_owned(),
            Self::Available => "the api and the webapp are available".to_owned(),
        }
    }
}

fn is_rolled_out(deployment: &Deployment) -> bool {
    let wanted = deployment
        .spec
        .as_ref()
        .and_then(|spec| spec.replicas)
        .unwrap_or(1);
    let Some(status) = deployment.status.as_ref() else {
        return false;
    };
    let observed_current_spec = status.observed_generation >= deployment.metadata.generation;
    observed_current_spec
        && status.updated_replicas.unwrap_or(0) >= wanted
        && status.available_replicas.unwrap_or(0) >= wanted
}

pub fn ready_condition(
    previous: Option<&Condition>,
    readiness: &Readiness,
    generation: Option<i64>,
    now: Time,
) -> Condition {
    let status = readiness.status();
    let last_transition_time = match previous {
        Some(previous) if previous.status == status => previous.last_transition_time.clone(),
        _ => now,
    };
    Condition {
        type_: READY.to_owned(),
        status: status.to_owned(),
        reason: readiness.reason().to_owned(),
        message: readiness.message(),
        observed_generation: generation,
        last_transition_time,
    }
}

#[cfg(test)]
mod tests {
    use k8s_openapi::{
        api::apps::v1::{DeploymentSpec, DeploymentStatus},
        jiff::Timestamp,
    };
    use kube::api::ObjectMeta;

    use super::*;

    fn at(second: i64) -> Time {
        Time(Timestamp::from_second(second).unwrap())
    }

    fn deployment(wanted: i32, updated: i32, available: i32, observed: i64) -> Deployment {
        Deployment {
            metadata: ObjectMeta {
                generation: Some(2),
                ..ObjectMeta::default()
            },
            spec: Some(DeploymentSpec {
                replicas: Some(wanted),
                ..DeploymentSpec::default()
            }),
            status: Some(DeploymentStatus {
                observed_generation: Some(observed),
                updated_replicas: Some(updated),
                available_replicas: Some(available),
                ..DeploymentStatus::default()
            }),
        }
    }

    #[test]
    fn the_cluster_is_available_once_every_deployment_is_rolled_out() {
        let api = deployment(2, 2, 2, 2);
        let webapp = deployment(2, 2, 2, 2);
        assert_eq!(
            Readiness::of_deployments(&[&api, &webapp]),
            Readiness::Available
        );
    }

    #[test]
    fn the_cluster_is_progressing_while_a_deployment_lags() {
        let ready = deployment(2, 2, 2, 2);
        let lagging = [
            deployment(2, 2, 1, 2),
            deployment(2, 1, 2, 2),
            deployment(2, 2, 2, 1),
            Deployment::default(),
        ];
        for deployment in &lagging {
            assert_eq!(
                Readiness::of_deployments(&[&ready, deployment]),
                Readiness::Progressing,
                "{:?}",
                deployment.status
            );
        }
    }

    #[test]
    fn a_cluster_scaled_to_zero_is_available() {
        let stopped = deployment(0, 0, 0, 2);
        assert_eq!(Readiness::of_deployments(&[&stopped]), Readiness::Available);
    }

    #[test]
    fn only_an_available_cluster_is_ready() {
        let ready = |readiness: &Readiness| ready_condition(None, readiness, Some(1), at(0)).status;

        assert_eq!(ready(&Readiness::Available), "True");
        for readiness in [
            Readiness::Invalid(InvalidCluster::NameTooLong),
            Readiness::Migrating,
            Readiness::MigrationFailed,
            Readiness::Progressing,
        ] {
            assert_eq!(ready(&readiness), "False", "{readiness:?}");
        }
    }

    #[test]
    fn the_transition_time_only_moves_when_readiness_flips() {
        let migrating = ready_condition(None, &Readiness::Migrating, Some(1), at(10));
        let progressing =
            ready_condition(Some(&migrating), &Readiness::Progressing, Some(1), at(20));
        let available = ready_condition(Some(&progressing), &Readiness::Available, Some(1), at(30));

        assert_eq!(migrating.last_transition_time, at(10));
        assert_eq!(progressing.last_transition_time, at(10));
        assert_eq!(progressing.reason, "Progressing");
        assert_eq!(available.last_transition_time, at(30));
    }

    #[test]
    fn the_condition_names_the_generation_it_describes() {
        let condition = ready_condition(None, &Readiness::Available, Some(7), at(0));
        assert_eq!(condition.observed_generation, Some(7));
    }
}
