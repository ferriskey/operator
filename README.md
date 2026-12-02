# FerrisKey operator

Kubernetes operator for [FerrisKey](https://github.com/ferriskey/ferriskey). It deploys the FerrisKey API and webapp from one `FerrisKeyCluster` resource.

For each `FerrisKeyCluster` the operator creates, in the same namespace:

- an admin password Secret, generated once and never rewritten,
- a database migration Job, once per `spec.version`,
- the API Deployment and Service,
- the webapp ConfigMap, Deployment and Service.

Every child is owned by the `FerrisKeyCluster`: deleting it deletes them.

PostgreSQL is not managed. Ingress, `HTTPRoute` and FerrisKey objects (realms, clients) are not managed either.

## Install

```bash
helm install ferriskey-operator charts/ferriskey-operator \
  --namespace ferriskey-system --create-namespace
```

Set `watchNamespaces` to restrict the operator, and its RBAC, to a list of namespaces.

## Create a cluster

The database Secret must hold the keys `host`, `port`, `dbname`, `user` and `password`. The `<cluster>-app` Secret created by CloudNativePG has them.

```yaml
apiVersion: ferriskey.rs/v1alpha1
kind: FerrisKeyCluster
metadata:
  name: main
  namespace: iam
spec:
  version: "0.11.0"
  replicas: 2
  database:
    secretRef:
      name: pg-app
  api:
    apiUrl: https://iam.example.com/api
    webappUrl: https://iam.example.com
    allowedOrigins:
      - https://iam.example.com
  admin:
    email: admin@example.com
```

```bash
kubectl get ferriskeyclusters -n iam
kubectl get secret main-admin -n iam -o jsonpath='{.data.password}' | base64 -d
```

`metadata.name` is limited to 40 characters. The `Ready` condition reports `Migrating`, `MigrationFailed`, `Progressing`, `Available` or `InvalidCluster`.

## Develop

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo run --example crdgen        # after changing src/crd.rs
./tests/e2e/run.sh                # needs docker, k3d, helm, kubectl
```

The end to end script creates its own k3d cluster with its own kubeconfig and deletes it on exit. Set `KEEP_CLUSTER=1` to keep it.
