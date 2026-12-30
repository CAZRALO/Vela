// Ported from Peripheral Battery & Device Hub: crates/core/src/services/alert_eval.rs
use crate::platform::peripheral_protocols::{ChargingKind, DeviceKind};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlertSeverity {
    Low = 0,
    Critical = 1,
    Full = 2,
}

#[derive(Debug, Clone)]
pub struct AlertSettings {
    pub low_battery_threshold: i32,
    pub critical_battery_threshold: i32,
    pub notify_on_full_charge: bool,
}

impl Default for AlertSettings {
    fn default() -> Self {
        Self {
            low_battery_threshold: 20,
            critical_battery_threshold: 10,
            notify_on_full_charge: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AlertDeviceSnapshot {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub kind: DeviceKind,
    pub battery_percent: Option<i32>,
    pub charging_state: ChargingKind,
    pub connected: bool,
    pub notifications_enabled: bool,
    pub is_hidden: bool,
    pub custom_low_threshold: Option<i32>,
    pub custom_critical_threshold: Option<i32>,
    pub snooze_until_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct BatteryAlertEvent {
    pub device_id: String,
    pub device_name: String,
    pub transport: String,
    pub battery_percent: i32,
    pub severity: AlertSeverity,
    #[allow(dead_code)]
    pub device_kind: DeviceKind,
}

#[derive(Default)]
pub struct AlertEvaluationService {
    active_triggered_tier: HashMap<String, AlertSeverity>,
    full_charge_notified: HashSet<String>,
}

impl AlertEvaluationService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate(
        &mut self,
        devices: &[AlertDeviceSnapshot],
        settings: &AlertSettings,
        now_utc: Option<DateTime<Utc>>,
    ) -> Vec<BatteryAlertEvent> {
        let now = now_utc.unwrap_or_else(Utc::now);
        let mut alerts = Vec::new();

        for device in devices {
            if !device.connected || !device.notifications_enabled || device.is_hidden {
                continue;
            }
            let Some(pct) = device.battery_percent else { continue };
            let key = device.id.to_lowercase();

            let low_threshold = device.custom_low_threshold.unwrap_or(settings.low_battery_threshold);
            let critical_threshold = low_threshold.min(
                device
                    .custom_critical_threshold
                    .unwrap_or(settings.critical_battery_threshold),
            );

            if device.charging_state == ChargingKind::Full
                || (device.charging_state == ChargingKind::Charging && pct >= 100)
            {
                self.active_triggered_tier.remove(&key);
                if settings.notify_on_full_charge && self.full_charge_notified.insert(key) {
                    alerts.push(BatteryAlertEvent {
                        device_id: device.id.clone(),
                        device_name: device.name.clone(),
                        transport: device.transport.clone(),
                        battery_percent: pct,
                        severity: AlertSeverity::Full,
                        device_kind: device.kind,
                    });
                }
                continue;
            } else if pct < 95 {
                self.full_charge_notified.remove(&key);
            }

            if device.charging_state == ChargingKind::Charging {
                self.active_triggered_tier.remove(&key);
                continue;
            }

            if pct > low_threshold + 5 {
                self.active_triggered_tier.remove(&key);
                continue;
            }

            if let Some(snooze) = device.snooze_until_utc {
                if snooze > now {
                    continue;
                }
            }

            let target_severity = if pct <= critical_threshold {
                AlertSeverity::Critical
            } else if pct <= low_threshold {
                AlertSeverity::Low
            } else {
                continue;
            };

            if let Some(&prev) = self.active_triggered_tier.get(&key) {
                if prev == target_severity || prev == AlertSeverity::Critical {
                    continue;
                }
            }

            self.active_triggered_tier.insert(key, target_severity);
            alerts.push(BatteryAlertEvent {
                device_id: device.id.clone(),
                device_name: device.name.clone(),
                transport: device.transport.clone(),
                battery_percent: pct,
                severity: target_severity,
                device_kind: device.kind,
            });
        }

        alerts
    }

    #[allow(dead_code)]
    pub fn clear_device_state(&mut self, device_id: &str) {
        let key = device_id.to_lowercase();
        self.active_triggered_tier.remove(&key);
        self.full_charge_notified.remove(&key);
    }
}
