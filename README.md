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
helm install ferriskey-operator oci://ghcr.io/ferriskey/charts/ferriskey-operator \
  --namespace ferriskey-system --create-namespace
```

Add `--version <chart version>` to pin the chart. To install from a clone, replace the `oci://` reference with `charts/ferriskey-operator`.

Set `watchNamespaces` to restrict the operator, and its RBAC, to a list of namespaces.

## Verify the image

The image `ghcr.io/ferriskey/ferriskey-operator` is built for amd64 and arm64. It carries an SBOM and a provenance attestation, and is signed with cosign keyless. Verifying needs cosign 3 or later: cosign 2.4 reports `no signatures found`.

```bash
cosign verify ghcr.io/ferriskey/ferriskey-operator:<tag> \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  --certificate-identity-regexp '^https://github.com/ferriskey/operator/\.github/workflows/docker\.yaml@'
```

Each commit on `main` that changes the image publishes `sha-<commit>` and moves `latest`. A `v<version>` tag publishes `<version>` and `sha-<commit>`.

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

## Release

1. Set the new version in `Cargo.toml` (`version`) and in `charts/ferriskey-operator/Chart.yaml` (`version` and `appVersion`), then merge.
2. Push the tag `v<version>` on that commit.

The tag publishes the image, then the chart. A change to the chart alone needs a new chart `version` and no tag: the merge to `main` publishes it.
