use chrono::{DateTime, Duration, Utc};

use crate::error::{AppError, AppResult};
use crate::models::PlayerAccount;

/// Authoritative stamina regeneration rate: 1 stamina every 5 minutes (300 seconds).
pub const STAMINA_REGEN_INTERVAL_SECS: i64 = 300;

/// Recalculates offline stamina regeneration up to `account.max_stamina`.
///
/// Returns `true` when `current_stamina` or `last_stamina_timestamp` changed so callers know
/// whether to persist the updated fields back to MongoDB. Over-capped stamina is preserved.
pub fn recalculate_stamina(account: &mut PlayerAccount, now: DateTime<Utc>) -> bool {
    if account.current_stamina >= account.max_stamina {
        return false;
    }

    let elapsed_secs = now
        .signed_duration_since(account.last_stamina_timestamp)
        .num_seconds();
    if elapsed_secs < STAMINA_REGEN_INTERVAL_SECS {
        return false;
    }

    let ticks = u64::try_from(elapsed_secs / STAMINA_REGEN_INTERVAL_SECS).unwrap_or(0);
    if ticks == 0 {
        return false;
    }

    let missing = u64::from(account.max_stamina - account.current_stamina);
    if ticks >= missing {
        account.current_stamina = account.max_stamina;
        account.last_stamina_timestamp = now;
    } else {
        let gained = u32::try_from(ticks).unwrap_or(u32::MAX);
        account.current_stamina += gained;
        let consumed_secs = i64::try_from(ticks)
            .unwrap_or(i64::MAX)
            .saturating_mul(STAMINA_REGEN_INTERVAL_SECS);
        account.last_stamina_timestamp += Duration::seconds(consumed_secs);
    }

    account.updated_at = now;
    true
}

/// Returns seconds remaining until the next stamina point regenerates (`0` when full/over-capped).
pub fn seconds_until_next_stamina(account: &PlayerAccount, now: DateTime<Utc>) -> u64 {
    if account.current_stamina >= account.max_stamina {
        return 0;
    }

    let elapsed_secs = now
        .signed_duration_since(account.last_stamina_timestamp)
        .num_seconds()
        .max(0);
    let remainder = elapsed_secs % STAMINA_REGEN_INTERVAL_SECS;
    u64::try_from(STAMINA_REGEN_INTERVAL_SECS - remainder).unwrap_or(0)
}

/// Recalculates stamina, checks balance, and deducts `cost`, starting the regen timer if crossing below cap.
pub fn deduct_stamina(account: &mut PlayerAccount, cost: u32, now: DateTime<Utc>) -> AppResult<()> {
    recalculate_stamina(account, now);

    if account.current_stamina < cost {
        return Err(AppError::Validation(format!(
            "Insufficient stamina: required {cost}, available {}",
            account.current_stamina
        )));
    }

    let was_at_or_above_cap = account.current_stamina >= account.max_stamina;
    account.current_stamina -= cost;
    if was_at_or_above_cap && account.current_stamina < account.max_stamina {
        account.last_stamina_timestamp = now;
    }
    account.updated_at = now;
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::models::{AccountStatus, PlayerSettings};

    fn account_with_stamina(current: u32, max: u32, last_ts: DateTime<Utc>) -> PlayerAccount {
        PlayerAccount {
            user_id: "usr_stamina_test".to_string(),
            auth_links: vec![],
            operative_name: "SHADOW_LEAD".to_string(),
            level: 10,
            xp: 1000,
            current_stamina: current,
            max_stamina: max,
            last_stamina_timestamp: last_ts,
            credits: 1000,
            cyber_cores: 10,
            cyber_parts: 20,
            blueprints: 1,
            trigger_chips: 2,
            settings_json: PlayerSettings::default(),
            b_completed_ftue: true,
            role: crate::models::UserRole::Player,
            status: AccountStatus::Active,
            refresh_token_version: 1,
            created_at: last_ts,
            updated_at: last_ts,
            last_login_at: None,
        }
    }

    #[test]
    fn no_regen_before_five_minutes_or_when_clock_skewed() {
        let base = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let mut acc = account_with_stamina(50, 120, base);

        assert!(!recalculate_stamina(&mut acc, base + Duration::seconds(299)));
        assert_eq!(acc.current_stamina, 50);
        assert_eq!(
            seconds_until_next_stamina(&acc, base + Duration::seconds(299)),
            1
        );

        assert!(!recalculate_stamina(&mut acc, base - Duration::seconds(60)));
        assert_eq!(acc.current_stamina, 50);
    }

    #[test]
    fn regenerates_multi_ticks_and_preserves_partial_elapsed_remainder() {
        let base = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let mut acc = account_with_stamina(80, 120, base);

        // 17 minutes = 3 full 5m ticks (+3 stamina) with 2m (120s) remainder
        let now = base + Duration::minutes(17);
        assert!(recalculate_stamina(&mut acc, now));
        assert_eq!(acc.current_stamina, 83);
        assert_eq!(acc.last_stamina_timestamp, base + Duration::minutes(15));
        assert_eq!(seconds_until_next_stamina(&acc, now), 180);
    }

    #[test]
    fn caps_at_max_stamina_and_preserves_overcap() {
        let base = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let mut acc = account_with_stamina(118, 120, base);

        let now = base + Duration::minutes(60);
        assert!(recalculate_stamina(&mut acc, now));
        assert_eq!(acc.current_stamina, 120);
        assert_eq!(acc.last_stamina_timestamp, now);
        assert_eq!(seconds_until_next_stamina(&acc, now), 0);

        let mut overcapped = account_with_stamina(150, 120, base);
        assert!(!recalculate_stamina(&mut overcapped, now));
        assert_eq!(overcapped.current_stamina, 150);
    }

    #[test]
    fn deduct_stamina_validates_and_restarts_timer_from_cap() {
        let base = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let later = base + Duration::minutes(20);
        let mut acc = account_with_stamina(120, 120, base);

        deduct_stamina(&mut acc, 15, later).expect("deduct succeeds");
        assert_eq!(acc.current_stamina, 105);
        assert_eq!(acc.last_stamina_timestamp, later);

        let err = deduct_stamina(&mut acc, 200, later).expect_err("insufficient stamina");
        assert!(matches!(err, AppError::Validation(_)));
    }
}
