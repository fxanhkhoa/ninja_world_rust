# Ninja World — Local MongoDB Fixtures

Sample documents for all 8 authoritative MongoDB collections (`snake_case`, matching `src/models/*.rs` and verified by `cargo test --test fixtures_validation`).

## Included Collections

| File | Docs | Contents |
| :--- | :--- | :--- |
| `player_accounts.json` | 3 | Veteran (`usr_fixture_vet_01`), Guest (`usr_fixture_guest_01`), Suspended (`usr_fixture_suspended_01`) |
| `custom_hero_profiles.json` | 2 | Lv. 24 fully-geared Raiden & Lv. 1 starter Raiden |
| `operative_instances.json` | 6 | Reiko, Jinx, Xenon for both Veteran and Guest |
| `cyber_gear_instances.json` | 16 | All 6 `GearSlot`s, all 5 `GearRarity` tiers, `ghost_protocol` & `cascade_matrix` sets, +1..+15, locked/favorite & dismantle spares |
| `squad_presets.json` | 3 | `preset_campaign` (active), `preset_boss_rush`, and Guest `preset_01` |
| `campaign_progress.json` | 5 | Sector 1.1–1.3 cleared (with stars/combos) + 1.4 unlocked for Veteran; 1.1 unlocked for Guest |
| `battle_sessions.json` | 2 | 1 `completed` session (with `INPUT_CONTRACT`, `OUTPUT_CONTRACT`, `rewards_granted`) & 1 `active` session |
| `promo_redemptions.json` | 1 | `NEOEDO2099` redeemed by `usr_fixture_vet_01` |

## Seeding Local MongoDB

```bash
cd backend/ninja-world-api

# 1. Import into local MongoDB (defaults: mongodb://127.0.0.1:27017, db: ninja_world)
./fixtures/seed.sh --drop

# 2. Import using a specific URI (use single quotes around URIs containing '&')
./fixtures/seed.sh --uri 'mongodb+srv://user:pass@cluster.mongodb.net/?retryWrites=true&w=majority' --db ninja_world --drop

# 3. Or read MONGO_URI / MONGO_DB_NAME directly from .env (handles unquoted '&' safely)
./fixtures/seed.sh --env-file .env --drop
```

If your API is running (`cargo run`), startup `ensure_indexes(&db)` creates all unique/compound indexes automatically (or restart the API after `--drop`).

## Ready-to-Use Test Personas (`POST /v1/auth/oauth`)

- **Veteran (`usr_fixture_vet_01`, Lv. 24 `SHADOW_LEAD`, Steam + Apple linked):**
  ```bash
  curl -s -X POST http://127.0.0.1:8081/v1/auth/oauth \
    -H "Content-Type: application/json" \
    -d '{"provider":"steam","provider_token":"dev:76561198000020991"}'
  ```
- **Suspended account (`usr_fixture_suspended_01`, expects `403 FORBIDDEN`):**
  ```bash
  curl -s -X POST http://127.0.0.1:8081/v1/auth/oauth \
    -H "Content-Type: application/json" \
    -d '{"provider":"google_play","provider_token":"dev:gp_suspended_01"}'
  ```
- **Fresh Guest (`usr_fixture_guest_01`, no `auth_links`):** seeded directly in MongoDB for DB/profile testing.
