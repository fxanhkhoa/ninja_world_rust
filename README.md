# Ninja World — Authoritative Rust Backend

Authoritative backend service for **Ninja World**, a cyberpunk tactical RPG with a **UE 5.8 C++** client. Built in Rust using **Axum 0.8**, **Tokio**, **MongoDB 8.x** (`mongodb` 3.x driver + `bson` 2.x), and strict `snake_case` JSON contracts aligned with GDD v1.0.

## Tech Stack

- **Language / Runtime:** Rust (Edition 2021), `tokio` (full async runtime)
- **HTTP Framework & Middleware:** `axum` 0.8, `tower-http` 0.6 (`cors`, `trace`)
- **Database:** MongoDB 8.x via official `mongodb` 3.x driver & `bson` 2.x (`chrono-0_4`)
- **Serialization & Types:** `serde`, `serde_json`, `chrono` (UTC RFC3339), `uuid`
- **Observability & Errors:** `tracing`, `tracing-subscriber`, `thiserror`, `dotenvy`
- **Containerization:** Multi-stage `Dockerfile` + `docker-compose.yml`

## Project Layout

```text
ninja_world_rust/
├── README.md
└── backend/
    └── ninja-world-api/
        ├── .dockerignore
        ├── .env.example
        ├── Cargo.toml
        ├── Dockerfile
        ├── docker-compose.yml
        ├── fixtures/
        │   ├── README.md                  # Fixture catalog & test persona curl commands
        │   ├── seed.sh                    # mongoimport / mongosh fixture seeder
        │   └── *.json                     # Sample documents for all 8 collections
        └── src/
            ├── app.rs                     # Axum router, CORS middleware, /health handler
            ├── config.rs                  # Environment config loader & validator
            ├── error.rs                   # Unified AppError & JSON error envelope
            ├── lib.rs                     # Library module exports
            ├── main.rs                    # Tokio boot, DB/index init, graceful shutdown
            ├── db/
            │   ├── mod.rs
            │   └── mongo.rs               # AppState, connect_mongo, ensure_indexes
            ├── middleware/
            │   ├── mod.rs
            │   └── auth.rs                # HS256 JWT signing/verification & AuthUser extractor
            ├── models/
            │   ├── mod.rs
            │   ├── account.rs             # PlayerAccount, AuthProvider, PlayerSettings, Promo
            │   ├── campaign.rs            # CampaignProgress, StageDefinition, MasteryCriteria
            │   ├── combat_contract.rs     # CombatVerb, CombatInputContract, CombatOutputContract, BattleSession
            │   ├── gear.rs                # GearSlot, GearRarity, CyberGearInstance
            │   ├── hero.rs                # CustomHeroProfile, OperativeInstance, StatBlock
            │   └── squad.rs               # SquadPreset, FormationPosition
            └── routes/
                ├── mod.rs
                ├── auth.rs                # /v1/auth/guest, /oauth, /link, /refresh, /logout + seeding
                ├── campaign.rs            # /v1/campaign/stages, /v1/campaign/sweep (3-star Auto-Sweep)
                ├── combat.rs              # /v1/combat/start, /v1/combat/complete (INPUT/OUTPUT contracts)
                ├── gear.rs                # /v1/gear, /equip, /auto-equip, /enhance, /forge, /flags, /dismantle
                ├── hero.rs                # /v1/heroes, /raiden/cosmetics, /skill-tree/unlock, /protocols, /{operative_id}/upgrade
                ├── patcher.rs             # /v1/patch/manifest (UE 5.8 pak metadata + regions)
                ├── profile.rs             # /v1/profile, /v1/settings, /v1/promo/redeem, /v1/account
                └── squad.rs               # /v1/squad/presets, /v1/squad/presets/{preset_id}
            └── services/
                ├── mod.rs
                ├── combat_service.rs      # Enemy wave gen, contract builder, anti-cheat & reward math
                ├── gear_service.rs        # +1..+15 enhance milestones, forge recipes, auto-equip, dismantle
                ├── stamina.rs             # Authoritative offline stamina regeneration calculator
                └── stat_compiler.rs       # Authoritative stat, set bonus, and 4-hero chain compiler
        └── tests/
            ├── e2e_api.rs                 # Live HTTP & MongoDB E2E test suite
            ├── fixtures_validation.rs     # Validates all 8 fixture JSON files & cross-refs
            └── full_loop.rs               # Full loop: Guest -> Profile -> Squad -> Enhance -> Combat -> Sweep
```

## Quickstart

### Option 1: Docker Compose (Recommended)

Builds and boots `ninja-world-api`, connecting to an already-running **MongoDB 8.x** instance via `MONGO_URI` (defaults to `mongodb://host.docker.internal:27017` on port `API_PORT:-8081`):

```bash
cd backend/ninja-world-api
cp .env.example .env
# Set MONGO_URI (e.g. mongodb://host.docker.internal:27017) and optional API_PORT in .env
docker compose up --build
```

Verify the server is healthy:

```bash
curl http://localhost:8081/health
```

### Option 2: Local Cargo Development

Requires **Rust** (1.80+ recommended) and a running **MongoDB 8.x** instance:

```bash
cd backend/ninja-world-api
cp .env.example .env
# Edit .env if your MongoDB URI or JWT_SECRET differs
cargo run
```

Run unit tests and offline HTTP E2E tests:

```bash
cd backend/ninja-world-api
cargo test
```

### Seeding Local Fixtures

Import sample data for all 8 collections from `backend/ninja-world-api/fixtures/` using `mongoimport` or `mongosh` (see [fixtures/README.md](backend/ninja-world-api/fixtures/README.md) for test personas):

```bash
cd backend/ninja-world-api

# Default local MongoDB (mongodb://127.0.0.1:27017, db: ninja_world)
./fixtures/seed.sh --drop

# Specific authenticated MongoDB URI (wrap URI in single quotes)
./fixtures/seed.sh --uri 'mongodb://<user>:<password>@<host>:27017/?authSource=admin' --db ninja_world --drop

# Or load MONGO_URI / MONGO_DB_NAME directly from .env
./fixtures/seed.sh --env-file .env --drop
```

## Testing

### Unit & Offline HTTP Tests

Covers configuration parsing (`src/config.rs`), `AppError` HTTP/JSON envelopes (`src/error.rs`), CORS/routing (`src/app.rs`), `snake_case` JSON/BSON round-trips for all GDD v1.0 domain models (`src/models/*.rs`), and live TCP `GET /health` -> `503 SERVICE_UNAVAILABLE` when MongoDB is unreachable (`tests/e2e_api.rs`):

```bash
cd backend/ninja-world-api
cargo test
```

### Live MongoDB End-to-End Tests

The `#[ignore]` E2E tests in `tests/e2e_api.rs` spin up isolated per-test databases (`ninja_world_e2e_<uuid>`), verify `GET /health` (`200 OK`) and CORS headers, assert all 8 collections' index creation (including sparse unique `auth_links.provider_key` and `409 CONFLICT` on duplicate keys), and round-trip typed documents across all 8 collections before dropping the test database:

```bash
cd backend/ninja-world-api
# Ensure MongoDB 8.x is running (if not already started):
# docker run -d --name mongodb -p 27017:27017 mongo:8
E2E_MONGO_URI=mongodb://127.0.0.1:27017 cargo test --test e2e_api -- --ignored
```

To run both unit and live MongoDB E2E tests together:

```bash
E2E_MONGO_URI=mongodb://127.0.0.1:27017 cargo test -- --include-ignored
```

## Environment Configuration

Loaded automatically from `.env` (via `dotenvy`) or process environment variables in `src/config.rs`:

| Variable | Required | Default | Description |
| :--- | :--- | :--- | :--- |
| `MONGO_URI` | Yes | — | MongoDB connection string (e.g. `mongodb://localhost:27017`) |
| `MONGO_DB_NAME` | No | `ninja_world` | Target MongoDB database name |
| `JWT_SECRET` | Yes | — | Secret key for signing JWTs (minimum 16 characters) |
| `JWT_ACCESS_TTL_SECS` | No | `900` | Access token lifetime in seconds (must be `> 0`) |
| `JWT_REFRESH_TTL_SECS` | No | `2592000` | Refresh token lifetime in seconds (must be `> 0`) |
| `BIND_ADDR` | No | `0.0.0.0:8081` | Socket bind address (`ip:port`) |
| `CORS_ALLOWED_ORIGINS` | No | `""` (permissive) | Comma-separated allowed origins; empty or `*` allows any origin |
| `RUST_LOG` | No | `ninja_world_api=debug,tower_http=debug,info` | Tracing log level filter |

## API Endpoints & Error Format

### Interactive API Docs (Swagger UI)

- **`GET /docs`** (and **`/swagger-ui`**) — Interactive Swagger UI with "Try it out" enabled for testing endpoints directly in the browser.
- **`GET /api-docs/openapi.json`** — OpenAPI 3.1 JSON specification.

### Health Check

- **`GET /health`** — Executes a live `ping` command against MongoDB and returns `200 OK`:

```json
{
  "status": "ok",
  "service": "ninja-world-api",
  "version": "0.1.0",
  "database": "connected",
  "timestamp": "2026-12-17T02:00:00Z"
}
```

If MongoDB is unreachable, returns `503 Service Unavailable`.

### Authentication (`/v1/auth`)

- **`POST /v1/auth/guest`** — Creates a Guest account, seeds starter Raiden + Reiko/Jinx/Xenon + Ghost Protocol & Cascade Matrix gear + Sector 1.1 progress, and returns a JWT pair.
- **`POST /v1/auth/oauth`** — Authenticates or registers via Social/Platform OAuth (`google_play`, `apple`, `steam`, `epic`).
- **`POST /v1/auth/link`** *(Bearer JWT required)* — Upgrades a Guest account (or attaches another social provider) without losing progress.
- **`POST /v1/auth/refresh`** — Rotates a refresh token (`refresh_token_version`) and issues a new JWT pair.
- **`POST /v1/auth/logout`** *(Bearer JWT required)* — Increments `refresh_token_version` to revoke active refresh tokens.

### Profile, Settings, Promo & Patcher (`/v1`)

- **`GET /v1/profile`** *(Bearer JWT required)* — Recalculates offline stamina regeneration (1 / 5m up to `max_stamina`), persists if changed, and returns the full hydrated snapshot (`account`, `raiden_profile`, `operatives`, `gear`, `presets`, `campaign_progress`).
- **`PUT /v1/settings`** *(Bearer JWT required)* — Validates and persists `settings_json` (including `battle_prefs`: `speed`, `auto_chain`, `ult_cam_anim`).
- **`POST /v1/promo/redeem`** *(Bearer JWT required)* — Atomically redeems promo codes (`NEOEDO2099`, `KAGE01`, `SHADOWSYNC`) via unique `(user_id, code)` index (`409 Conflict` on duplicate).
- **`DELETE /v1/account`** *(Bearer JWT required)* — Permanently deletes the player's documents across all 8 MongoDB collections.
- **`GET /v1/patch/manifest?platform=desktop|mobile&version=1.0.0`** — Returns UE 5.8 differential `.pak` chunks and regional server endpoints.

### Standard Error Envelope

All error responses serialize consistently via `AppError` (`src/error.rs`):

```json
{
  "error": {
    "code": "CONFLICT",
    "message": "Resource already exists"
  }
}
```

MongoDB duplicate key violations (`11000`) automatically map to `409 Conflict` (`"CONFLICT"`).

## MongoDB Collections & Indexes

`ensure_indexes(&db)` runs at startup (`src/db/mongo.rs`) across all 8 authoritative collections:

| Collection | Indexes | Options |
| :--- | :--- | :--- |
| `player_accounts` | `user_id`, `auth_links.provider_key` | `user_id`: unique; `auth_links.provider_key`: sparse + unique |
| `custom_hero_profiles` | `user_id` | unique |
| `operative_instances` | `(user_id, operative_id)` | unique |
| `cyber_gear_instances` | `(user_id, slot)`, `(user_id, owner_operative_id)` | standard compound indexes |
| `squad_presets` | `(user_id, preset_id)` | unique |
| `campaign_progress` | `(user_id, stage_id)` | unique |
| `battle_sessions` | `session_id`, `(user_id, status)` | `session_id`: unique |
| `promo_redemptions` | `(user_id, code)` | unique |

## GDD v1.0 Domain Models & Combat Contracts

All enums and structs serialize in **`snake_case`** to match UE 5.8 `INPUT_CONTRACT.JSON` and `OUTPUT_CONTRACT.JSON`:

- **`CombatVerb`** (7 verbs): `strike`, `displace`, `trigger`, `chain`, `stealth`, `craft`, `execute`
- **`GearSlot`** (6 slots): `plasma_blade`, `stealth_rig`, `neural_visor`, `thruster_boots`, `cyber_implant`, `protocol_core`
- **`GearRarity`** (5 tiers): `standard`, `prototype`, `military`, `syndicate`, `void_tech`
- **`AuthProvider`** (5 providers): `guest`, `google_play`, `apple`, `steam`, `epic`
- **`CombatInputContract`**: Server-issued deterministic battle payload (`stage_id`, `team_abcd`, `enemy_efgh`, `battle_prefs`, `expected_seed_salt`, `issued_at`)
- **`CombatOutputContract`**: Client-submitted encounter telemetry (`outcome_evaluation`, `performance_telemetry`, `combat_analytics`, `replay_seed`)
