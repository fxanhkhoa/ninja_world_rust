use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Difficulty tier for campaign missions and tactical encounters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageDifficulty {
    Story,
    Tactical,
    Nightmare,
    VoidProtocol,
}

/// Three-star mission mastery flags shared between campaign records and combat output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageStarObjectives {
    pub cleared: bool,
    pub no_operative_downed: bool,
    pub within_turn_limit: bool,
}

/// Per-player, per-stage campaign progression record stored in `campaign_progress`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CampaignProgress {
    pub user_id: String,
    pub stage_id: String,
    pub chapter_id: String,
    pub difficulty: StageDifficulty,
    pub unlocked: bool,
    pub cleared: bool,
    pub stars_earned: u8,
    pub objectives: StageStarObjectives,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_turn_count: Option<u32>,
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
    fn campaign_progress_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let progress = CampaignProgress {
            user_id: "usr_001".to_string(),
            stage_id: "ch1_s03".to_string(),
            chapter_id: "ch1".to_string(),
            difficulty: StageDifficulty::VoidProtocol,
            unlocked: true,
            cleared: true,
            stars_earned: 3,
            objectives: StageStarObjectives {
                cleared: true,
                no_operative_downed: true,
                within_turn_limit: true,
            },
            best_turn_count: Some(6),
            clear_count: 4,
            first_cleared_at: Some(now),
            last_attempted_at: Some(now),
            updated_at: now,
        };

        let json_val = serde_json::to_value(&progress).unwrap();
        assert_eq!(json_val["difficulty"], "void_protocol");

        let bson_doc = mongodb::bson::to_document(&progress).unwrap();
        let decoded: CampaignProgress = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(decoded.stars_earned, 3);
        assert_eq!(decoded.best_turn_count, Some(6));
    }
}
