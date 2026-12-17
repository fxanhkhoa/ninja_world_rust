use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Tactical deployment coordinate on the pre-battle squad formation grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FormationPosition {
    pub row: u8,
    pub col: u8,
}

/// Single operative slot within a saved squad preset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SquadSlotAssignment {
    pub slot_index: u8,
    pub operative_id: String,
    pub is_leader: bool,
    pub position: FormationPosition,
}

/// Player's saved tactical squad loadout stored in `squad_presets`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SquadPreset {
    pub user_id: String,
    pub preset_id: String,
    pub name: String,
    pub is_active: bool,
    #[serde(default)]
    pub members: Vec<SquadSlotAssignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tactical_protocol_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn squad_preset_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let preset = SquadPreset {
            user_id: "usr_001".to_string(),
            preset_id: "preset_alpha".to_string(),
            name: "Alpha Strike Team".to_string(),
            is_active: true,
            members: vec![
                SquadSlotAssignment {
                    slot_index: 0,
                    operative_id: "op_hero".to_string(),
                    is_leader: true,
                    position: FormationPosition { row: 0, col: 1 },
                },
                SquadSlotAssignment {
                    slot_index: 1,
                    operative_id: "op_viper_01".to_string(),
                    is_leader: false,
                    position: FormationPosition { row: 2, col: 0 },
                },
            ],
            tactical_protocol_id: Some("stealth_infiltration".to_string()),
            created_at: now,
            updated_at: now,
        };

        let json_str = serde_json::to_string(&preset).unwrap();
        let decoded_json: SquadPreset = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded_json.members.len(), 2);
        assert!(decoded_json.members[0].is_leader);

        let bson_doc = mongodb::bson::to_document(&preset).unwrap();
        let decoded_bson: SquadPreset = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(
            decoded_bson.tactical_protocol_id.as_deref(),
            Some("stealth_infiltration")
        );
    }
}
