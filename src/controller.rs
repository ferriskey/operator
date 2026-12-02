use std::{fmt::Debug, sync::Arc, time::Duration};

use futures::{StreamExt, future};
use k8s_openapi::{
    NamespaceResourceScope,
    api::{apps::v1::Deployment, batch::v1::Job, core::v1::Secret},
    apimachinery::pkg::apis::meta::v1::Time,
    jiff::Timestamp,
};
use kube::{
    Api, Client, Resource, ResourceExt,
    api::{Patch, PatchParams, PostParams},
    runtime::{Controller, controller::Action, watcher},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use thiserror::Error;
use tracing::{info, warn};

use crate::{
    cluster::Cluster,
    crd::{FerrisKeyCluster, FerrisKeyClusterStatus},
    resources::{
        MANAGED_BY_LABEL, MANAGER,
        admin::{self, AdminPassword},
        api,
        migration::{self, MigrationPhase},
        webapp,
    },
    scope::WatchScope,
    status::{READY, Readiness, ready_condition},
};

const CONFLICT: u16 = 409;
const STEADY_RESYNC: Duration = Duration::from_secs(300);
const MIGRATION_POLL: Duration = Duration::from_secs(15);
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(30);

#[derive(Debug, Error)]
pub enum ReconcileError {
    #[error("kubernetes api call failed: {0}")]
    Kube(#[from] kube::Error),
    #[error("child resource has no name")]
    UnnamedChild,
}

struct Context {
    client: Client,
}

pub async fn run(client: Client, scope: &WatchScope) {
    let namespaces: Vec<Option<&str>> = match scope {
        WatchScope::Cluster => vec![None],
        WatchScope::Namespaces(namespaces) => {
            namespaces.iter().map(|name| Some(name.as_str())).collect()
        }
    };
    let context = Arc::new(Context {
        client: client.clone(),
    });

    future::join_all(namespaces.into_iter().map(|namespace| {
        let owned = watcher::Config::default().labels(&format!("{MANAGED_BY_LABEL}={MANAGER}"));
        Controller::new(
            scoped::<FerrisKeyCluster>(&client, namespace),
            watcher::Config::default(),
        )
        .owns(scoped::<Deployment>(&client, namespace), owned.clone())
        .owns(scoped::<Job>(&client, namespace), owned)
        .shutdown_on_signal()
        .run(reconcile, retry_later, Arc::clone(&context))
        .for_each(|outcome| async move {
            if let Ok((cluster, _)) = outcome {
                info!(name = %cluster.name, namespace = ?cluster.namespace, "reconciled");
            }
        })
    }))
    .await;
}

fn scoped<K>(client: &Client, namespace: Option<&str>) -> Api<K>
where
    K: Resource<Scope = NamespaceResourceScope>,
    K::DynamicType: Default,
{
    match namespace {
        Some(namespace) => Api::namespaced(client.clone(), namespace),
        None => Api::all(client.clone()),
    }
}

fn retry_later(cluster: Arc<FerrisKeyCluster>, error: &ReconcileError, _: Arc<Context>) -> Action {
    warn!(name = %cluster.name_any(), %error, "reconciliation failed");
    Action::requeue(RETRY_AFTER_ERROR)
}

async fn reconcile(
    resource: Arc<FerrisKeyCluster>,
    context: Arc<Context>,
) -> Result<Action, ReconcileError> {
    let cluster = match Cluster::try_from(resource.as_ref()) {
        Ok(cluster) => cluster,
        Err(cause) => {
            report(&context.client, &resource, &Readiness::Invalid(cause), None).await?;
            return Ok(Action::await_change());
        }
    };
    let client = &context.client;

    ensure_admin_secret(client, &cluster).await?;

    let migrated_version = resource
        .status
        .as_ref()
        .and_then(|status| status.migrated_version.as_deref());
    if migrated_version != Some(cluster.spec.version.as_str()) {
        match migrate(client, &cluster).await? {
            MigrationPhase::Succeeded => {}
            MigrationPhase::Running => {
                report(client, &resource, &Readiness::Migrating, migrated_version).await?;
                return Ok(Action::requeue(MIGRATION_POLL));
            }
            MigrationPhase::Failed => {
                report(
                    client,
                    &resource,
                    &Readiness::MigrationFailed,
                    migrated_version,
                )
                .await?;
                return Ok(Action::requeue(STEADY_RESYNC));
            }
        }
    }

    apply(client, &cluster, &webapp::config_map(&cluster)).await?;
    apply(client, &cluster, &api::service(&cluster)).await?;
    apply(client, &cluster, &webapp::service(&cluster)).await?;
    let api = apply(client, &cluster, &api::deployment(&cluster)).await?;
    let webapp = apply(client, &cluster, &webapp::deployment(&cluster)).await?;

    let readiness = Readiness::of_deployments(&[&api, &webapp]);
    report(client, &resource, &readiness, Some(&cluster.spec.version)).await?;

    Ok(Action::requeue(STEADY_RESYNC))
}

async fn ensure_admin_secret(client: &Client, cluster: &Cluster<'_>) -> Result<(), ReconcileError> {
    let secrets: Api<Secret> = Api::namespaced(client.clone(), &cluster.namespace);
    if secrets
        .get_opt(&cluster.admin_secret_name())
        .await?
        .is_some()
    {
        return Ok(());
    }
    let password = AdminPassword::generate(&mut rand::rng());
    create_unless_exists(&secrets, &admin::secret(cluster, &password)).await
}

async fn migrate(client: &Client, cluster: &Cluster<'_>) -> Result<MigrationPhase, ReconcileError> {
    let jobs: Api<Job> = Api::namespaced(client.clone(), &cluster.namespace);
    match jobs.get_opt(&cluster.migration_job_name()).await? {
        Some(job) => Ok(MigrationPhase::of(&job)),
        None => {
            create_unless_exists(&jobs, &migration::job(cluster)).await?;
            Ok(MigrationPhase::Running)
        }
    }
}

async fn create_unless_exists<K>(api: &Api<K>, resource: &K) -> Result<(), ReconcileError>
where
    K: Resource + Clone + Debug + Serialize + DeserializeOwned,
{
    match api.create(&PostParams::default(), resource).await {
        Ok(_) => Ok(()),
        Err(kube::Error::Api(status)) if status.code == CONFLICT => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn apply<K>(client: &Client, cluster: &Cluster<'_>, resource: &K) -> Result<K, ReconcileError>
where
    K: Resource<Scope = NamespaceResourceScope> + Clone + Debug + Serialize + DeserializeOwned,
    K::DynamicType: Default,
{
    let name = resource
        .meta()
        .name
        .as_deref()
        .ok_or(ReconcileError::UnnamedChild)?;
    let api: Api<K> = Api::namespaced(client.clone(), &cluster.namespace);
    let params = PatchParams::apply(MANAGER).force();
    Ok(api.patch(name, &params, &Patch::Apply(resource)).await?)
}

async fn report(
    client: &Client,
    resource: &FerrisKeyCluster,
    readiness: &Readiness,
    migrated_version: Option<&str>,
) -> Result<(), ReconcileError> {
    let Some(namespace) = resource.namespace() else {
        return Ok(());
    };
    let previous = resource
        .status
        .as_ref()
        .and_then(|status| status.conditions.iter().find(|c| c.type_ == READY));
    let status = FerrisKeyClusterStatus {
        conditions: vec![ready_condition(
            previous,
            readiness,
            resource.metadata.generation,
            Time(Timestamp::now()),
        )],
        migrated_version: migrated_version.map(str::to_owned),
    };
    if resource.status.as_ref() == Some(&status) {
        return Ok(());
    }
    let clusters: Api<FerrisKeyCluster> = Api::namespaced(client.clone(), &namespace);
    clusters
        .patch_status(
            &resource.name_any(),
            &PatchParams::default(),
            &Patch::Merge(json!({ "status": status })),
        )
        .await?;
    Ok(())
}
