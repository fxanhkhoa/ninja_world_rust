#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DROP_FLAG=""
URI_ARG=""
DB_ARG=""
ENV_FILE=""

usage() {
  cat <<'EOF'
Usage: seed.sh [OPTIONS]

Options:
  --uri <URI>        MongoDB URI (overrides MONGO_URI and --env-file)
  --db <NAME>        Target database name (overrides MONGO_DB_NAME; default: ninja_world)
  --env-file <PATH>  Load MONGO_URI and MONGO_DB_NAME safely from a .env file
  --drop             Drop each collection before importing fixture documents
  -h, --help         Show this help message
EOF
}

trim_and_unquote() {
  local val="$1"
  val="${val//$'\r'/}"
  val="${val#"${val%%[![:space:]]*}"}"
  val="${val%"${val##*[![:space:]]}"}"
  if [[ "$val" == \"*\" && "$val" == *\" && ${#val} -ge 2 ]]; then
    val="${val:1:${#val}-2}"
  elif [[ "$val" == \'*\' && "$val" == *\' && ${#val} -ge 2 ]]; then
    val="${val:1:${#val}-2}"
  fi
  printf '%s' "$val"
}

read_env_value() {
  local file="$1"
  local target_key="$2"
  local line=""
  local raw=""

  while IFS= read -r line || [[ -n "$line" ]]; do
    line="${line//$'\r'/}"
    [[ "$line" =~ ^[[:space:]]*(#|$) ]] && continue
    line="${line#export }"
    if [[ "$line" == "${target_key}="* ]]; then
      raw="${line#*=}"
      trim_and_unquote "$raw"
      return 0
    fi
  done < "$file"
  return 1
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --uri)
      [[ $# -ge 2 ]] || { echo "Error: --uri requires a value" >&2; exit 1; }
      URI_ARG="$2"
      shift 2
      ;;
    --db)
      [[ $# -ge 2 ]] || { echo "Error: --db requires a value" >&2; exit 1; }
      DB_ARG="$2"
      shift 2
      ;;
    --env-file)
      [[ $# -ge 2 ]] || { echo "Error: --env-file requires a value" >&2; exit 1; }
      ENV_FILE="$2"
      shift 2
      ;;
    --drop)
      DROP_FLAG="--drop"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

ENV_MONGO_URI=""
ENV_MONGO_DB_NAME=""
if [[ -n "$ENV_FILE" ]]; then
  [[ -f "$ENV_FILE" ]] || { echo "Error: env file not found: $ENV_FILE" >&2; exit 1; }
  ENV_MONGO_URI="$(read_env_value "$ENV_FILE" "MONGO_URI" || true)"
  ENV_MONGO_DB_NAME="$(read_env_value "$ENV_FILE" "MONGO_DB_NAME" || true)"
fi

MONGO_URI="$(trim_and_unquote "${URI_ARG:-${MONGO_URI:-${ENV_MONGO_URI:-mongodb://127.0.0.1:27017}}}")"
MONGO_DB_NAME="$(trim_and_unquote "${DB_ARG:-${MONGO_DB_NAME:-${ENV_MONGO_DB_NAME:-ninja_world}}}")"

if [[ -z "$MONGO_URI" || ( "$MONGO_URI" != mongodb://* && "$MONGO_URI" != mongodb+srv://* ) ]]; then
  echo "Error: invalid MONGO_URI scheme (must start with 'mongodb://' or 'mongodb+srv://')." >&2
  echo "Tip: wrap the URI in single quotes or pass '--env-file .env' so '&' or quotes are not mangled." >&2
  exit 1
fi

COLLECTIONS=(
  "player_accounts"
  "custom_hero_profiles"
  "operative_instances"
  "cyber_gear_instances"
  "squad_presets"
  "campaign_progress"
  "battle_sessions"
  "promo_redemptions"
)

if command -v mongoimport >/dev/null 2>&1; then
  uri_no_query="${MONGO_URI%%\?*}"
  db_args=()
  if [[ -n "$DB_ARG" || ! "$uri_no_query" =~ ^mongodb(\+srv)?://[^/]+/[^/]+ ]]; then
    if [[ "$uri_no_query" =~ ^mongodb(\+srv)?://[^/]+/[^/]+ ]]; then
      echo "Note: --db overrides database path in URI; omit '/<db>' from URI if mongoimport rejects both." >&2
    fi
    db_args=(--db="$MONGO_DB_NAME")
  fi

  for col in "${COLLECTIONS[@]}"; do
    file="${SCRIPT_DIR}/${col}.json"
    echo "Importing ${col}..."
    if [[ -n "$DROP_FLAG" ]]; then
      mongoimport --uri="$MONGO_URI" "${db_args[@]}" --collection="$col" --drop --jsonArray --file="$file"
    else
      mongoimport --uri="$MONGO_URI" "${db_args[@]}" --collection="$col" --jsonArray --file="$file"
    fi
  done
  echo "Done: imported ${#COLLECTIONS[@]} fixture collections."
elif command -v mongosh >/dev/null 2>&1; then
  export NW_FIXTURES_DIR="$SCRIPT_DIR"
  export NW_DB_NAME="$MONGO_DB_NAME"
  export NW_DROP="${DROP_FLAG:+true}"
  mongosh "$MONGO_URI" --quiet --eval '
    const fs = require("fs");
    const path = require("path");
    const dir = process.env.NW_FIXTURES_DIR;
    const targetDb = db.getSiblingDB(process.env.NW_DB_NAME);
    const shouldDrop = process.env.NW_DROP === "true";
    const cols = [
      "player_accounts",
      "custom_hero_profiles",
      "operative_instances",
      "cyber_gear_instances",
      "squad_presets",
      "campaign_progress",
      "battle_sessions",
      "promo_redemptions"
    ];
    for (const col of cols) {
      const docs = JSON.parse(fs.readFileSync(path.join(dir, col + ".json"), "utf8"));
      if (shouldDrop) {
        targetDb.getCollection(col).drop();
      }
      if (docs.length > 0) {
        targetDb.getCollection(col).insertMany(docs);
      }
      print(`Imported ${docs.length} docs into ${col}`);
    }
  '
else
  echo "Error: neither 'mongoimport' nor 'mongosh' was found on PATH." >&2
  echo "Install MongoDB Database Tools (brew install mongodb/brew/mongodb-database-tools) or mongosh and retry." >&2
  exit 1
fi
