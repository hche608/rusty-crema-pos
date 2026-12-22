use chrono::{DateTime, Duration, NaiveTime, Utc};
use chrono_tz::Tz;

/// Computes the session-anchored `business_date` (`YYYY-MM-DD`) in the store's local timezone
/// using `cutoff_time` (`HH:MM`, e.g., `"03:00"`).
///
/// Timestamps strictly before `cutoff_time` in the store's local timezone belong to the
/// previous calendar day's business date.
pub fn resolve_business_date(
    utc_timestamp: DateTime<Utc>,
    timezone_str: &str,
    cutoff_time_str: &str,
) -> Result<String, String> {
    let tz: Tz = timezone_str
        .parse()
        .map_err(|_| format!("Invalid store timezone: {timezone_str}"))?;
    let cutoff = NaiveTime::parse_from_str(cutoff_time_str, "%H:%M")
        .map_err(|_| format!("Invalid business_day_cutoff_time: {cutoff_time_str}"))?;

    let local_dt = utc_timestamp.with_timezone(&tz);
    let effective_date = if local_dt.time() < cutoff {
        local_dt.date_naive() - Duration::days(1)
    } else {
        local_dt.date_naive()
    };

    Ok(effective_date.format("%Y-%m-%d").to_string())
}
