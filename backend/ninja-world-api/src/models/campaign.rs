use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Three-star mastery criteria for a campaign stage (GDD Slide 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct StageMasteryCriteria {
    pub clear_all_enemies: bool,
    pub zero_operative_losses: bool,
    pub min_combo_chain: u32,
}

/// Static stage definition merged with player progress in `GET /v1/campaign/stages`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StageDefinition {
    pub sector_id: String,
    pub sector_name: String,
    pub stage_id: String,
    pub stage_code: String,
    pub stage_name: String,
    pub briefing: String,
    pub recommended_power: u32,
    pub stamina_cost: u32,
    pub is_boss_stage: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock_prerequisite_stage_id: Option<String>,
    pub mastery_criteria: StageMasteryCriteria,
}

/// Per-player, per-stage progression record stored in `campaign_progress`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignProgress {
    pub user_id: String,
    pub sector_id: String,
    pub stage_id: String,
    pub unlocked: bool,
    pub best_stars: u8,
    pub best_combo_chain: u32,
    pub clear_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_cleared_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_attempted_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn campaign_progress_and_stage_definition_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let progress = CampaignProgress {
            user_id: "usr_001".to_string(),
            sector_id: "sector_01".to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            unlocked: true,
            best_stars: 3,
            best_combo_chain: 14,
            clear_count: 4,
            first_cleared_at: Some(now),
            last_attempted_at: Some(now),
            updated_at: now,
        };

        let json_val = serde_json::to_value(&progress).unwrap();
        assert_eq!(json_val["sector_id"], "sector_01");
        assert_eq!(json_val["best_stars"], 3);
        assert_eq!(json_val["best_combo_chain"], 14);

        let bson_doc = mongodb::bson::to_document(&progress).unwrap();
        let decoded: CampaignProgress = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(decoded.stage_id, "sector_01_stage_1.3");
        assert_eq!(decoded.clear_count, 4);

        let stage = StageDefinition {
            sector_id: "sector_01".to_string(),
            sector_name: "SECTOR 01: NEO-EDO SHADOW DISTRICT".to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            stage_code: "1.3".to_string(),
            stage_name: "Blackout Conduit".to_string(),
            briefing: "Sabotage the Kurogane power relay before reinforcements arrive.".to_string(),
            recommended_power: 14_500,
            stamina_cost: 12,
            is_boss_stage: false,
            unlock_prerequisite_stage_id: Some("sector_01_stage_1.2".to_string()),
            mastery_criteria: StageMasteryCriteria {
                clear_all_enemies: true,
                zero_operative_losses: true,
                min_combo_chain: 8,
            },
        };
        let stage_json = serde_json::to_string(&stage).unwrap();
        let decoded_stage: StageDefinition = serde_json::from_str(&stage_json).unwrap();
        assert_eq!(decoded_stage.stage_name, "Blackout Conduit");
        assert_eq!(decoded_stage.mastery_criteria.min_combo_chain, 8);
    }
}
