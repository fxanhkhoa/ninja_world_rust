use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::Serialize;

use ninja_world_api::models::{
    BattleSession, CampaignProgress, CustomHeroProfile, CyberGearInstance, GearSlot,
    OperativeInstance, PlayerAccount, PromoRedemption, SquadPreset,
};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn load_and_round_trip<T>(file_name: &str) -> Vec<T>
where
    T: DeserializeOwned + Serialize,
{
    let path = fixtures_dir().join(file_name);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read fixture {}: {err}", path.display()));
    let items: Vec<T> = serde_json::from_str(&raw)
        .unwrap_or_else(|err| panic!("failed to deserialize fixture {file_name}: {err}"));

    assert!(
        !items.is_empty(),
        "fixture {file_name} must contain at least one document"
    );

    for (idx, item) in items.iter().enumerate() {
        let doc = mongodb::bson::to_document(item).unwrap_or_else(|err| {
            panic!("failed to encode {file_name}[{idx}] to BSON: {err}")
        });
        let _: T = mongodb::bson::from_document(doc).unwrap_or_else(|err| {
            panic!("failed to decode {file_name}[{idx}] from BSON: {err}")
        });
    }

    items
}

#[test]
fn all_8_collection_fixtures_deserialize_and_cross_reference_cleanly() {
    let accounts: Vec<PlayerAccount> = load_and_round_trip("player_accounts.json");
    let heroes: Vec<CustomHeroProfile> = load_and_round_trip("custom_hero_profiles.json");
    let operatives: Vec<OperativeInstance> = load_and_round_trip("operative_instances.json");
    let gear: Vec<CyberGearInstance> = load_and_round_trip("cyber_gear_instances.json");
    let squads: Vec<SquadPreset> = load_and_round_trip("squad_presets.json");
    let campaign: Vec<CampaignProgress> = load_and_round_trip("campaign_progress.json");
    let battles: Vec<BattleSession> = load_and_round_trip("battle_sessions.json");
    let promos: Vec<PromoRedemption> = load_and_round_trip("promo_redemptions.json");

    // 1. Verify unique user_id and auth_links.provider_key, and guest auth_links omission in raw JSON.
    let raw_accounts: Vec<serde_json::Value> = serde_json::from_str(
        &fs::read_to_string(fixtures_dir().join("player_accounts.json")).unwrap(),
    )
    .unwrap();
    let guest_raw = raw_accounts
        .iter()
        .find(|v| v["user_id"] == "usr_fixture_guest_01")
        .expect("guest account present");
    assert!(
        guest_raw.get("auth_links").is_none(),
        "guest fixture must omit auth_links for sparse unique index compatibility"
    );

    let mut seen_users = HashSet::new();
    let mut seen_provider_keys = HashSet::new();
    for acc in &accounts {
        assert!(
            seen_users.insert(acc.user_id.as_str()),
            "duplicate user_id in player_accounts.json: {}",
            acc.user_id
        );
        for link in &acc.auth_links {
            assert!(
                seen_provider_keys.insert(link.provider_key.as_str()),
                "duplicate provider_key in player_accounts.json: {}",
                link.provider_key
            );
        }
    }

    // 2. Index gear by gear_id and verify every equipped gear reference matches user, owner, and slot.
    let gear_by_id: HashMap<&str, &CyberGearInstance> =
        gear.iter().map(|g| (g.gear_id.as_str(), g)).collect();
    assert_eq!(gear_by_id.len(), gear.len(), "duplicate gear_id in fixture");

    let mut hero_keys = HashSet::new();
    for hero in &heroes {
        assert!(seen_users.contains(hero.user_id.as_str()));
        assert!(hero_keys.insert((hero.user_id.as_str(), hero.operative_id.as_str())));
        for slot in GearSlot::ALL {
            if let Some(gid) = hero.equipped_gear(slot) {
                let item = gear_by_id
                    .get(gid)
                    .unwrap_or_else(|| panic!("missing equipped gear {gid} for hero"));
                assert_eq!(item.user_id, hero.user_id);
                assert_eq!(item.slot, slot);
                assert_eq!(
                    item.owner_operative_id.as_deref(),
                    Some(hero.operative_id.as_str())
                );
            }
        }
    }

    let mut op_keys = HashSet::new();
    for op in &operatives {
        assert!(seen_users.contains(op.user_id.as_str()));
        assert!(op_keys.insert((op.user_id.as_str(), op.operative_id.as_str())));
        for slot in GearSlot::ALL {
            if let Some(gid) = op.equipped_gear(slot) {
                let item = gear_by_id
                    .get(gid)
                    .unwrap_or_else(|| panic!("missing equipped gear {gid} for operative"));
                assert_eq!(item.user_id, op.user_id);
                assert_eq!(item.slot, slot);
                assert_eq!(
                    item.owner_operative_id.as_deref(),
                    Some(op.operative_id.as_str())
                );
            }
        }
    }

    // 3. Verify squad presets reference valid heroes/operatives for the same user.
    for preset in &squads {
        assert!(seen_users.contains(preset.user_id.as_str()));
        assert!(
            hero_keys.contains(&(preset.user_id.as_str(), preset.slot_a_raiden_id.as_str())),
            "squad preset {} missing slot_a hero {}",
            preset.preset_id,
            preset.slot_a_raiden_id
        );
        for slot_op in preset.slots_bcd.iter().flatten() {
            assert!(
                op_keys.contains(&(preset.user_id.as_str(), slot_op.as_str())),
                "squad preset {} missing companion {}",
                preset.preset_id,
                slot_op
            );
        }
    }

    // 4. Verify campaign, battle sessions, and promo redemptions reference valid users.
    for cp in &campaign {
        assert!(seen_users.contains(cp.user_id.as_str()));
    }
    for session in &battles {
        assert!(seen_users.contains(session.user_id.as_str()));
    }
    for promo in &promos {
        assert!(seen_users.contains(promo.user_id.as_str()));
    }
}
