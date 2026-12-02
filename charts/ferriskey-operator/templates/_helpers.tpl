{{- define "ferriskey-operator.name" -}}
{{- .Values.nameOverride | default .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "ferriskey-operator.selectorLabels" -}}
app.kubernetes.io/name: ferriskey-operator
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "ferriskey-operator.labels" -}}
{{ include "ferriskey-operator.selectorLabels" . }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
{{- end -}}

{{- define "ferriskey-operator.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{ .Values.serviceAccount.name | default (include "ferriskey-operator.name" .) }}
{{- else -}}
{{ required "serviceAccount.name is required when serviceAccount.create is false" .Values.serviceAccount.name }}
{{- end -}}
{{- end -}}

{{- define "ferriskey-operator.rules" -}}
- apiGroups: ["ferriskey.rs"]
  resources: ["ferriskeyclusters"]
  verbs: ["get", "list", "watch"]
- apiGroups: ["ferriskey.rs"]
  resources: ["ferriskeyclusters/status"]
  verbs: ["get", "patch"]
- apiGroups: ["ferriskey.rs"]
  resources: ["ferriskeyclusters/finalizers"]
  verbs: ["update"]
- apiGroups: ["apps"]
  resources: ["deployments"]
  verbs: ["get", "list", "watch", "create", "patch"]
- apiGroups: ["batch"]
  resources: ["jobs"]
  verbs: ["get", "list", "watch", "create"]
- apiGroups: [""]
  resources: ["services", "configmaps"]
  verbs: ["get", "create", "patch"]
- apiGroups: [""]
  resources: ["secrets"]
  verbs: ["get", "create"]
{{- end -}}
