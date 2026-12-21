//! Request-log retention (`general_settings.maximum_spend_logs_retention_period`).
//!
//! When the period is set, the server deletes `request_logs` rows older than it once at
//! startup and then once per `maximum_spend_logs_retention_interval` (default `1d`).
//! Durations use the `budget_duration` format: `30s`, `10m`, `24h`, `30d`, `1w`, `1mo`.
//! Unset: rows are kept until the operator deletes them.

use anyhow::{anyhow, Result};
use chrono::{Duration as ChronoDuration, Utc};
use std::sync::Arc;
use std::time::Duration;

use super::DatabaseAdapter;
use crate::proxy::config::GeneralSettings;
use crate::proxy::governance::parse_duration;

/// Default time between sweeps.
pub const DEFAULT_SWEEP_INTERVAL: &str = "1d";

/// A parsed retention setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestLogRetention {
    /// Rows older than this are deleted.
    pub period: ChronoDuration,
    /// Time between sweeps.
    pub interval: Duration,
}

fn positive(name: &str, value: &str) -> Result<ChronoDuration> {
    match parse_duration(value) {
        Some(d) if d > ChronoDuration::zero() => Ok(d),
        _ => Err(anyhow!(
            "general_settings.{name}: invalid duration {value:?} (use e.g. 30d, 24h, 1w, 1mo)"
        )),
    }
}

impl RequestLogRetention {
    /// The retention setting from `general_settings`, or `None` when no period is set.
    /// An invalid or non-positive duration is an error.
    pub fn from_settings(general: Option<&GeneralSettings>) -> Result<Option<Self>> {
        let Some(general) = general else {
            return Ok(None);
        };
        let Some(period) = general
            .maximum_spend_logs_retention_period
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };
        let period = positive("maximum_spend_logs_retention_period", period)?;
        let interval = general
            .maximum_spend_logs_retention_interval
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SWEEP_INTERVAL);
        let interval = positive("maximum_spend_logs_retention_interval", interval)?
            .to_std()
            .map_err(|e| anyhow!("maximum_spend_logs_retention_interval: {e}"))?;
        Ok(Some(Self { period, interval }))
    }
}

/// Delete request logs older than `period`. Returns the number of rows deleted.
pub async fn sweep_request_logs(db: &dyn DatabaseAdapter, period: ChronoDuration) -> Result<u64> {
    let cutoff = Utc::now() - period;
    db.request_logs().delete_older_than(cutoff).await
}

/// Run a sweep now and then once per `retention.interval`, until the runtime stops.
/// A failed sweep is logged and retried at the next interval.
pub fn spawn_request_log_retention(
    db: Arc<dyn DatabaseAdapter>,
    retention: RequestLogRetention,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(retention.interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            match sweep_request_logs(db.as_ref(), retention.period).await {
                Ok(n) => tracing::info!(
                    deleted = n,
                    "request log retention: deleted rows older than the retention period"
                ),
                Err(e) => tracing::warn!(error = %e, "request log retention sweep failed"),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(period: Option<&str>, interval: Option<&str>) -> GeneralSettings {
        GeneralSettings {
            maximum_spend_logs_retention_period: period.map(str::to_string),
            maximum_spend_logs_retention_interval: interval.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn unset_means_no_retention() {
        assert_eq!(RequestLogRetention::from_settings(None).unwrap(), None);
        let g = settings(None, Some("1h"));
        assert_eq!(RequestLogRetention::from_settings(Some(&g)).unwrap(), None);
    }

    #[test]
    fn parses_period_and_default_interval() {
        let g = settings(Some("30d"), None);
        let r = RequestLogRetention::from_settings(Some(&g))
            .unwrap()
            .unwrap();
        assert_eq!(r.period, ChronoDuration::days(30));
        assert_eq!(r.interval, Duration::from_secs(86_400));

        let g = settings(Some("12h"), Some("15m"));
        let r = RequestLogRetention::from_settings(Some(&g))
            .unwrap()
            .unwrap();
        assert_eq!(r.period, ChronoDuration::hours(12));
        assert_eq!(r.interval, Duration::from_secs(900));
    }

    #[test]
    fn invalid_values_are_errors() {
        for (p, i) in [
            (Some("thirty days"), None),
            (Some("0d"), None),
            (Some("30"), None),
            (Some("30d"), Some("never")),
            (Some("30d"), Some("0s")),
        ] {
            let g = settings(p, i);
            assert!(
                RequestLogRetention::from_settings(Some(&g)).is_err(),
                "{p:?} / {i:?} should be rejected"
            );
        }
    }
}
