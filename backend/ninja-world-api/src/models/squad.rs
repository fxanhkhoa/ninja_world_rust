use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Tactical deployment coordinate and turn priority for a squad member in `INPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub struct FormationPosition {
    pub x: i32,
    pub y: i32,
    pub turn_priority: u8,
}

/// Player's saved 4-hero tactical loadout stored in `squad_presets` (Slot A Raiden + Slots B/C/D).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SquadPreset {
    pub user_id: String,
    pub preset_id: String,
    pub preset_name: String,
    pub is_active: bool,
    pub slot_a_raiden_id: String,
    #[schema(value_type = Vec<Option<String>>, min_items = 3, max_items = 3)]
    pub slots_bcd: [Option<String>; 3],
    #[schema(value_type = Vec<FormationPosition>, min_items = 4, max_items = 4)]
    pub formation_positions: [FormationPosition; 4],
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn squad_preset_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let preset = SquadPreset {
            user_id: "usr_001".to_string(),
            preset_id: "preset_campaign".to_string(),
            preset_name: "Campaign Alpha".to_string(),
            is_active: true,
            slot_a_raiden_id: "raiden".to_string(),
            slots_bcd: [
                Some("reiko".to_string()),
                Some("jinx".to_string()),
                Some("xenon".to_string()),
            ],
            formation_positions: [
                FormationPosition {
                    x: 1,
                    y: 2,
                    turn_priority: 1,
                },
                FormationPosition {
                    x: 2,
                    y: 1,
                    turn_priority: 2,
                },
                FormationPosition {
                    x: 0,
                    y: 3,
                    turn_priority: 3,
                },
                FormationPosition {
                    x: 2,
                    y: 3,
                    turn_priority: 4,
                },
            ],
            created_at: now,
            updated_at: now,
        };

        let json_str = serde_json::to_string(&preset).unwrap();
        let decoded_json: SquadPreset = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded_json.slot_a_raiden_id, "raiden");
        assert_eq!(decoded_json.slots_bcd[0].as_deref(), Some("reiko"));
        assert_eq!(decoded_json.formation_positions[3].turn_priority, 4);

        let bson_doc = mongodb::bson::to_document(&preset).unwrap();
        let decoded_bson: SquadPreset = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(decoded_bson.preset_name, "Campaign Alpha");
        assert_eq!(decoded_bson.slots_bcd[2].as_deref(), Some("xenon"));
    }
}
