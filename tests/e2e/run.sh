#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/../.."

K3D_CLUSTER="${K3D_CLUSTER:-ferriskey-operator-e2e}"
FERRISKEY_VERSION="${FERRISKEY_VERSION:-0.11.0}"
IMAGE_REPOSITORY="ferriskey-operator"
IMAGE_TAG="e2e"
OPERATOR_NAMESPACE="ferriskey-system"
NAMESPACE="iam"
NAME="main"

KUBECONFIG="$(mktemp)"
export KUBECONFIG

cleanup() {
  status=$?
  if [ "$status" -ne 0 ]; then
    kubectl get ferriskeyclusters,deployments,jobs,pods -n "$NAMESPACE" -o wide || true
    kubectl describe ferriskeycluster "$NAME" -n "$NAMESPACE" || true
    kubectl logs -n "$OPERATOR_NAMESPACE" -l app.kubernetes.io/name=ferriskey-operator --tail=100 || true
    kubectl logs -n "$NAMESPACE" -l app.kubernetes.io/instance="$NAME" --all-containers --tail=40 --prefix || true
  fi
  if [ "${KEEP_CLUSTER:-0}" != "1" ]; then
    k3d cluster delete "$K3D_CLUSTER" || true
  fi
  rm -f "$KUBECONFIG"
  exit "$status"
}
trap cleanup EXIT

step() {
  printf '\n==> %s\n' "$1"
}

step "create the k3d cluster $K3D_CLUSTER"
k3d cluster create "$K3D_CLUSTER" --wait --no-lb \
  --kubeconfig-update-default=false --kubeconfig-switch-context=false
k3d kubeconfig get "$K3D_CLUSTER" > "$KUBECONFIG"

step "build and load the operator image"
docker build -t "$IMAGE_REPOSITORY:$IMAGE_TAG" .
k3d image import "$IMAGE_REPOSITORY:$IMAGE_TAG" -c "$K3D_CLUSTER"

step "install the chart"
helm upgrade --install ferriskey-operator charts/ferriskey-operator \
  --namespace "$OPERATOR_NAMESPACE" --create-namespace \
  --set image.repository="$IMAGE_REPOSITORY" --set image.tag="$IMAGE_TAG" \
  --wait --timeout 120s

step "start postgres"
database_password="$(openssl rand -hex 16)"
kubectl create namespace "$NAMESPACE"
kubectl create secret generic pg-app -n "$NAMESPACE" \
  --from-literal=host=postgres \
  --from-literal=port=5432 \
  --from-literal=dbname=ferriskey \
  --from-literal=user=ferriskey \
  --from-literal=password="$database_password"
kubectl apply -n "$NAMESPACE" -f tests/e2e/postgres.yaml
kubectl rollout status deployment/postgres -n "$NAMESPACE" --timeout 180s

step "create the FerrisKeyCluster"
sed "s/__VERSION__/$FERRISKEY_VERSION/" tests/e2e/cluster.yaml | kubectl apply -n "$NAMESPACE" -f -
kubectl wait ferriskeycluster/"$NAME" -n "$NAMESPACE" --for=condition=Ready --timeout 600s
kubectl get ferriskeycluster "$NAME" -n "$NAMESPACE"

step "the admin password survives a new reconciliation"
password_before="$(kubectl get secret "$NAME-admin" -n "$NAMESPACE" -o jsonpath='{.metadata.resourceVersion}')"
jobs_before="$(kubectl get jobs -n "$NAMESPACE" -o name | sort)"
kubectl patch ferriskeycluster "$NAME" -n "$NAMESPACE" --type merge -p '{"spec":{"replicas":2}}'
kubectl wait ferriskeycluster/"$NAME" -n "$NAMESPACE" \
  --for=jsonpath='{.status.conditions[0].observedGeneration}'=2 --timeout 120s
kubectl wait ferriskeycluster/"$NAME" -n "$NAMESPACE" --for=condition=Ready --timeout 300s
password_after="$(kubectl get secret "$NAME-admin" -n "$NAMESPACE" -o jsonpath='{.metadata.resourceVersion}')"
jobs_after="$(kubectl get jobs -n "$NAMESPACE" -o name | sort)"
[ "$password_before" = "$password_after" ] || { echo "the admin secret was rewritten"; exit 1; }
[ "$jobs_before" = "$jobs_after" ] || { echo "the migration ran again"; exit 1; }
[ "$(kubectl get deployment "$NAME-api" -n "$NAMESPACE" -o jsonpath='{.status.availableReplicas}')" = "2" ] \
  || { echo "the api was not scaled to 2"; exit 1; }

step "deleting the cluster removes its children"
kubectl delete ferriskeycluster "$NAME" -n "$NAMESPACE" --wait
kubectl wait -n "$NAMESPACE" --for=delete --timeout 120s \
  deployment/"$NAME-api" deployment/"$NAME-webapp" \
  service/"$NAME-api" service/"$NAME-webapp" \
  configmap/"$NAME-webapp" secret/"$NAME-admin"

printf '\ne2e passed\n'
