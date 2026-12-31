//! Settings that customers, sites and groups may override. Both sides use this catalogue,
//! so the server validates exactly what agents understand.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    pub key: &'static str,
    pub minimum: i64,
    pub maximum: i64,
    pub default: i64,
    /// Holds for the whole customer; sites and groups cannot differ.
    pub tenant_only: bool,
}

impl Setting {
    pub const fn clamp(&self, value: i64) -> i64 {
        if value < self.minimum {
            self.minimum
        } else if value > self.maximum {
            self.maximum
        } else {
            value
        }
    }
}

pub const LOW_SPACE_PERCENT: Setting = Setting {
    key: "health.low_space_percent",
    minimum: 1,
    maximum: 50,
    default: 10,
    tenant_only: false,
};
/// Never above the low-space limit; agents lower it to that limit.
pub const CRITICAL_SPACE_PERCENT: Setting = Setting {
    key: "health.critical_space_percent",
    minimum: 1,
    maximum: 50,
    default: 5,
    tenant_only: false,
};
pub const UPDATE_WARNING_DAYS: Setting = Setting {
    key: "health.update_warning_days",
    minimum: 1,
    maximum: 365,
    default: 35,
    tenant_only: false,
};
/// Never below the warning limit; agents raise it to that limit.
pub const UPDATE_CRITICAL_DAYS: Setting = Setting {
    key: "health.update_critical_days",
    minimum: 1,
    maximum: 365,
    default: 60,
    tenant_only: false,
};
pub const SIGNATURE_WARNING_DAYS: Setting = Setting {
    key: "health.signature_warning_days",
    minimum: 1,
    maximum: 90,
    default: 3,
    tenant_only: false,
};
/// Never below the warning limit; agents raise it to that limit.
pub const SIGNATURE_CRITICAL_DAYS: Setting = Setting {
    key: "health.signature_critical_days",
    minimum: 1,
    maximum: 90,
    default: 7,
    tenant_only: false,
};

/// Server-side: how long a device may stay offline before an alert opens.
pub const OFFLINE_ALERT_MINUTES: Setting = Setting {
    key: "alerts.offline_minutes",
    minimum: 1,
    maximum: 1440,
    default: 5,
    tenant_only: false,
};

/// Server-side: 0 for test devices, 1 for the pilot, 2 for the rest. Lower ones get a new agent
/// earlier.
pub const AGENT_RING: Setting = Setting {
    key: "agent.ring",
    minimum: 0,
    maximum: 2,
    default: 2,
    tenant_only: false,
};

/// Server-side: how long the output of scripts is kept; it may hold anything.
pub const RETENTION_OUTPUT_DAYS: Setting = Setting {
    key: "retention.output_days",
    minimum: 1,
    maximum: 3650,
    default: 30,
    tenant_only: true,
};
/// Server-side: how long finished runs, terminals, restarts, updates, joins and alerts are kept.
pub const RETENTION_HISTORY_DAYS: Setting = Setting {
    key: "retention.history_days",
    minimum: 30,
    maximum: 3650,
    default: 365,
    tenant_only: true,
};

/// Server-side: how long recordings of remote sessions are kept; zero means that none are made.
pub const RECORDING_DAYS: Setting = Setting {
    key: "recording.days",
    minimum: 0,
    maximum: 365,
    default: 0,
    tenant_only: true,
};

pub const SETTINGS: [Setting; 11] = [
    LOW_SPACE_PERCENT,
    CRITICAL_SPACE_PERCENT,
    UPDATE_WARNING_DAYS,
    UPDATE_CRITICAL_DAYS,
    SIGNATURE_WARNING_DAYS,
    SIGNATURE_CRITICAL_DAYS,
    OFFLINE_ALERT_MINUTES,
    AGENT_RING,
    RETENTION_OUTPUT_DAYS,
    RETENTION_HISTORY_DAYS,
    RECORDING_DAYS,
];

pub fn find(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|setting| setting.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_defaults_in_range() {
        for (index, setting) in SETTINGS.iter().enumerate() {
            assert_eq!(setting.clamp(setting.default), setting.default);
            assert!(
                SETTINGS[..index]
                    .iter()
                    .all(|other| other.key != setting.key)
            );
            assert_eq!(find(setting.key), Some(setting));
        }
        assert_eq!(LOW_SPACE_PERCENT.clamp(0), 1);
        assert_eq!(LOW_SPACE_PERCENT.clamp(99), 50);
        assert_eq!(find("health.unknown"), None);
    }
}
