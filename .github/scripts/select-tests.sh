#!/usr/bin/env bash
set -euo pipefail

BASE_REF="${1:-}"
HEAD_REF="${2:-HEAD}"

if [ -z "${CHANGED_FILES_OVERRIDE:-}" ]; then
  if [ -z "$BASE_REF" ]; then
    echo "Usage: $0 <base_ref> [head_ref]" >&2
    exit 1
  fi
  CHANGED_FILES="$(git diff --name-only "${BASE_REF}...${HEAD_REF}")"
else
  CHANGED_FILES="${CHANGED_FILES_OVERRIDE}"
fi

run_unit=false
unit_all=false
unit_filters=""

run_e2e=false
e2e_all=false
e2e_filters_all_for_targets=false
e2e_targets=""
e2e_filters=""

append_unique() {
  local current="$1"
  local item="$2"
  case " $current " in
    *" $item "*) printf '%s' "$current" ;;
    *)
      if [ -z "$current" ]; then
        printf '%s' "$item"
      else
        printf '%s %s' "$current" "$item"
      fi
      ;;
  esac
}

while IFS= read -r file; do
  [ -z "$file" ] && continue

  case "$file" in
    *.md|*/.dockerignore|.dockerignore|*/.env.example|.env.example|.gitignore)
      continue
      ;;
    backend/ninja-world-api/Cargo.toml|\
    backend/ninja-world-api/Cargo.lock|\
    backend/ninja-world-api/src/lib.rs|\
    backend/ninja-world-api/src/main.rs|\
    backend/ninja-world-api/src/db/*|\
    .github/workflows/ci.yml|\
    .github/scripts/select-tests.sh)
      run_unit=true
      unit_all=true
      run_e2e=true
      e2e_all=true
      ;;
    backend/ninja-world-api/src/app.rs|\
    backend/ninja-world-api/src/openapi.rs|\
    backend/ninja-world-api/assets/*)
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "app::tests")"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "e2e_api")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_health_")"
      ;;
    backend/ninja-world-api/src/config.rs)
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "config::tests")"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "e2e_api")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_health_")"
      ;;
    backend/ninja-world-api/src/error.rs)
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "error::tests")"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "e2e_api")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_health_")"
      ;;
    backend/ninja-world-api/src/models/mod.rs)
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "models::")"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "e2e_api")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_indexes_")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_all_8_collections_")"
      ;;
    backend/ninja-world-api/src/models/*.rs)
      model_name="${file#backend/ninja-world-api/src/models/}"
      model_name="${model_name%.rs}"
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "models::${model_name}::tests")"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "e2e_api")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_indexes_")"
      e2e_filters="$(append_unique "$e2e_filters" "e2e_all_8_collections_")"
      ;;
    backend/ninja-world-api/src/*.rs)
      rel="${file#backend/ninja-world-api/src/}"
      rel="${rel%.rs}"
      rel="${rel%/mod}"
      mod_path="${rel//\//::}"
      run_unit=true
      unit_filters="$(append_unique "$unit_filters" "${mod_path}::")"
      run_e2e=true
      e2e_all=true
      ;;
    backend/ninja-world-api/tests/*.rs)
      target_name="${file#backend/ninja-world-api/tests/}"
      target_name="${target_name%.rs}"
      run_e2e=true
      e2e_targets="$(append_unique "$e2e_targets" "$target_name")"
      e2e_filters_all_for_targets=true
      ;;
    *)
      ;;
  esac
done <<< "$CHANGED_FILES"

if [ "$unit_all" = true ]; then
  unit_filters=""
fi

if [ "$e2e_all" = true ]; then
  e2e_targets=""
  e2e_filters=""
elif [ "$e2e_filters_all_for_targets" = true ]; then
  e2e_filters=""
fi

emit_output() {
  local key="$1"
  local val="$2"
  echo "${key}=${val}"
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    echo "${key}=${val}" >> "$GITHUB_OUTPUT"
  fi
}

emit_output "run_unit" "$run_unit"
emit_output "unit_filters" "$unit_filters"
emit_output "run_e2e" "$run_e2e"
emit_output "e2e_targets" "$e2e_targets"
emit_output "e2e_filters" "$e2e_filters"
