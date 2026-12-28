// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::config::AppConfig;
use crate::profile::{PerformanceMode, ProfileManager};
use crate::tuning::{CustomTuningConfig, TuningManager};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct Settings {
    pub mode: PerformanceMode,
    pub silent: bool,
    pub fan: bool,
}

impl Settings {
    pub fn saved(cfg: &AppConfig) -> Self {
        let mode = PerformanceMode::from_i32(cfg.performance_mode);
        Self {
            mode,
            silent: mode == PerformanceMode::Rage && cfg.is_silent_turbo(),
            fan: cfg.fan_boost,
        }
    }
    pub fn select(self, mode: PerformanceMode) -> Self {
        Self {
            mode,
            silent: self.mode == mode && self.silent,
            fan: false,
        }
    }
    pub fn sub_mode(self) -> i32 {
        i32::from(!self.silent)
    }
    fn only_fan_changed(self, next: Self) -> bool {
        self.fan != next.fan && self.mode == next.mode && self.silent == next.silent
    }
    fn save(self, cfg: &mut AppConfig) {
        cfg.performance_mode = self.mode.to_i32();
        cfg.turbo_sub_mode = self.sub_mode();
        cfg.fan_boost = self.fan;
        cfg.mark_dirty();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Manual,
    Adjust,
    Automatic(u64),
    Restore(u64),
    Disconnect(u64),
    Startup,
}

#[derive(Default)]
pub(crate) struct Modes {
    pub actual: Option<Settings>,
    temporary: Option<(u64, Settings)>,
}

impl Modes {
    pub fn restore_for(&self, owner: u64) -> Option<Settings> {
        self.temporary
            .filter(|(id, _)| *id == owner)
            .map(|(_, settings)| settings)
    }
    pub fn target(&self, cfg: &AppConfig) -> Settings {
        if self.temporary.is_some() {
            self.actual.unwrap_or_else(|| Settings::saved(cfg))
        } else {
            Settings::saved(cfg)
        }
    }
    pub fn change(
        &mut self,
        cfg: &mut AppConfig,
        target: Settings,
        origin: Origin,
        tuning: Option<CustomTuningConfig>,
    ) -> Result<String, String> {
        self.transition(cfg, target, origin, tuning, &mut Hardware::default())
    }
    fn transition(
        &mut self,
        cfg: &mut AppConfig,
        target: Settings,
        origin: Origin,
        tuning: Option<CustomTuningConfig>,
        hw: &mut impl Apply,
    ) -> Result<String, String> {
        if let Origin::Automatic(owner) = origin {
            if self.temporary.is_some_and(|(id, _)| id != owner) {
                return Err("另一个控制中心正在自动切换模式".into());
            }
            if self.actual.is_none() {
                return Err("尚未确认当前模式，暂停自动切换".into());
            }
        }
        if let Origin::Restore(owner) | Origin::Disconnect(owner) = origin {
            if self.restore_for(owner) != Some(target) {
                return Err("没有该连接的临时模式".into());
            }
            // 断开的连接不会重试，即使回写失败也不能继续占用自动切换。
            if matches!(origin, Origin::Disconnect(_)) {
                self.temporary = None;
            }
        }
        let previous = self.actual.unwrap_or_else(|| Settings::saved(cfg));
        let old_tuning = &cfg.custom_tuning;
        let wanted = tuning.as_ref().unwrap_or(old_tuning);
        if origin == Origin::Adjust && self.actual == Some(target) {
            return hw.run(Step::Verify(target), wanted);
        }
        let boost_only = origin == Origin::Adjust
            && target.fan
            && self.actual.is_some_and(|old| old.only_fan_changed(target));
        if !boost_only && target.mode == PerformanceMode::Custom {
            wanted.validate()?;
        }
        let from_unknown = self.actual.is_none();
        let result = if boost_only {
            // 开强冷只触发一次；关强冷仍需恢复当前档位及自定义风扇曲线。
            hw.run(Step::Fan(true), wanted)
                .and_then(|_| hw.run(Step::VerifyBoost, wanted))
        } else {
            program(hw, previous, target, wanted, from_unknown, false)
        };
        let message = match result {
            Ok(msg) => msg,
            Err(e) => {
                // 即便复位自定义时中途失败，也尝试还原所有旧设置。
                let restored = program(hw, target, previous, old_tuning, from_unknown, true);
                if let Err(re) = restored {
                    self.actual = None;
                    return Err(format!("{e}；回滚未完整确认：{re}"));
                }
                self.actual = Some(previous);
                return Err(format!("{e}；已恢复原模式"));
            }
        };
        self.actual = Some(target);
        match origin {
            Origin::Automatic(owner) => {
                self.temporary.get_or_insert((owner, previous));
            }
            Origin::Restore(_) | Origin::Disconnect(_) => self.temporary = None,
            Origin::Startup => {}
            Origin::Adjust if self.temporary.is_some() => {}
            Origin::Manual | Origin::Adjust => {
                self.temporary = None;
                if let Some(tuning) = tuning {
                    cfg.custom_tuning = tuning;
                }
                target.save(cfg);
            }
        }
        Ok(message)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    DisableCustom,
    Silent(bool),
    Tune,
    Profile(PerformanceMode),
    Fan(bool),
    VerifyBoost,
    Verify(Settings),
}
trait Apply {
    fn run(&mut self, step: Step, tuning: &CustomTuningConfig) -> Result<String, String>;
}

fn program(
    hw: &mut impl Apply,
    from: Settings,
    to: Settings,
    tuning: &CustomTuningConfig,
    unknown: bool,
    rollback: bool,
) -> Result<String, String> {
    let mut steps = Vec::with_capacity(7);
    if from.fan || unknown || rollback {
        steps.push(Step::Fan(false));
    }
    if to.mode != PerformanceMode::Custom && (from.mode == PerformanceMode::Custom || unknown) {
        steps.push(Step::DisableCustom);
    }
    steps.push(Step::Silent(to.silent));
    if to.mode == PerformanceMode::Custom {
        steps.push(Step::Tune);
    }
    steps.push(Step::Profile(to.mode));
    if to.fan {
        steps.push(Step::Fan(true));
    }
    steps.push(Step::Verify(to));
    let mut messages = vec![];
    let mut failures = vec![];
    let fan_only = !unknown && from.only_fan_changed(to);
    for step in steps {
        match hw.run(step, tuning) {
            Ok(_) if matches!(step, Step::Verify(_)) && !fan_only => {}
            Ok(_) if matches!(step, Step::Profile(_)) && fan_only => {}
            Ok(msg) if !msg.is_empty() => messages.push(msg),
            Ok(_) => {}
            Err(err) if rollback => failures.push(err),
            Err(err) => return Err(err),
        }
    }
    if failures.is_empty() {
        Ok(messages.join("；"))
    } else {
        Err(failures.join("；"))
    }
}

#[derive(Default)]
struct Hardware {
    profile: ProfileManager,
    tuning: TuningManager,
}

impl Apply for Hardware {
    fn run(&mut self, step: Step, config: &CustomTuningConfig) -> Result<String, String> {
        match step {
            Step::DisableCustom => self.tuning.enable_custom_mode(false)?,
            Step::Silent(value) => self.tuning.set_silent_turbo(value)?,
            Step::Tune => return self.tuning.apply_tuning(config),
            Step::Profile(mode) => return self.profile.apply_mode(mode),
            Step::Fan(value) => self.profile.set_boost_flag(value)?,
            Step::VerifyBoost => return self.profile.verify_boost(),
            Step::Verify(target) => return self.profile.verify_mode(target),
        }
        Ok(String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PerformanceMode::*;
    #[derive(Default)]
    struct Mock {
        fail: Vec<usize>,
        log: Vec<Step>,
    }
    impl Apply for Mock {
        fn run(&mut self, step: Step, _: &CustomTuningConfig) -> Result<String, String> {
            self.log.push(step);
            if self.fail.contains(&self.log.len()) {
                Err(format!("fault {step:?}"))
            } else {
                Ok(String::new())
            }
        }
    }
    const SILENT: Settings = Settings {
        mode: Rage,
        silent: true,
        fan: true,
    };

    #[test]
    fn boost_only_writes_the_trigger_then_restores_the_profile_on_disable() {
        for mode in [Balanced, Office, Rage, Custom] {
            let base = Settings {
                mode,
                silent: mode == Rage,
                fan: false,
            };
            let boosted = Settings { fan: true, ..base };
            let mut cfg = AppConfig::default();
            base.save(&mut cfg);
            let mut modes = Modes {
                actual: Some(base),
                temporary: None,
            };
            let mut hw = Mock::default();
            modes
                .transition(&mut cfg, boosted, Origin::Adjust, None, &mut hw)
                .unwrap();
            assert_eq!(hw.log, [Step::Fan(true), Step::VerifyBoost]);
            assert_eq!(Settings::saved(&cfg), boosted);
            hw.log.clear();
            modes
                .transition(&mut cfg, boosted, Origin::Adjust, None, &mut hw)
                .unwrap();
            assert_eq!(hw.log, [Step::Verify(boosted)]);
            hw.log.clear();
            modes
                .transition(&mut cfg, base, Origin::Adjust, None, &mut hw)
                .unwrap();
            assert_eq!(hw.log.first(), Some(&Step::Fan(false)));
            assert_eq!(hw.log.contains(&Step::Tune), mode == Custom);
            assert!(hw.log.ends_with(&[Step::Profile(mode), Step::Verify(base)]));
            assert_eq!(Settings::saved(&cfg), base);
        }
    }

    #[test]
    fn failed_boost_cannot_commit_or_lose_a_temporary_profile() {
        let base = SILENT.select(Office);
        let mut cfg = AppConfig::default();
        SILENT.save(&mut cfg);
        let mut modes = Modes {
            actual: Some(base),
            temporary: Some((7, SILENT)),
        };
        for fail in [1, 2] {
            let mut hw = Mock {
                fail: vec![fail],
                ..Default::default()
            };
            let boosted = Settings { fan: true, ..base };
            assert!(
                modes
                    .transition(&mut cfg, boosted, Origin::Adjust, None, &mut hw)
                    .is_err()
            );
            assert_eq!(hw.log.last(), Some(&Step::Verify(base)));
            assert_eq!(modes.actual, Some(base));
            assert_eq!(modes.restore_for(7), Some(SILENT));
            assert_eq!(Settings::saved(&cfg), SILENT);
        }
    }

    #[test]
    fn all_pairs_and_every_mid_write_failure_restore_the_entire_previous_profile() {
        let choices = [
            SILENT,
            SILENT.select(Balanced),
            SILENT.select(Office),
            SILENT.select(Custom),
        ];
        for old in choices {
            for new in choices {
                let mut hw = Mock::default();
                program(
                    &mut hw,
                    old,
                    new,
                    &CustomTuningConfig::default(),
                    false,
                    false,
                )
                .unwrap();
                for fail in 1..=hw.log.len() {
                    let mut hw = Mock {
                        fail: vec![fail],
                        ..Default::default()
                    };
                    let mut cfg = AppConfig::default();
                    old.save(&mut cfg);
                    let mut modes = Modes {
                        actual: Some(old),
                        temporary: None,
                    };
                    assert!(
                        modes
                            .transition(&mut cfg, new, Origin::Manual, None, &mut hw)
                            .is_err()
                    );
                    assert_eq!(hw.log.last(), Some(&Step::Verify(old)));
                    assert_eq!(modes.actual, Some(old));
                    assert_eq!(Settings::saved(&cfg), old);
                    assert!(hw.log[fail..].contains(&Step::Silent(old.silent)));
                    if old.mode == Custom {
                        assert!(hw.log[fail..].contains(&Step::Tune));
                    }
                    if old.fan {
                        assert!(hw.log[fail..].contains(&Step::Fan(true)));
                    }
                }
            }
        }
    }
    #[test]
    fn rollback_failure_is_not_reported_as_synchronized() {
        let mut hw = Mock {
            fail: vec![1, 2],
            ..Default::default()
        };
        let mut modes = Modes {
            actual: Some(SILENT),
            temporary: None,
        };
        let err = modes
            .transition(
                &mut AppConfig::default(),
                SILENT.select(Office),
                Origin::Manual,
                None,
                &mut hw,
            )
            .unwrap_err();
        assert!(err.contains("回滚未完整确认"));
        assert_eq!(modes.actual, None);
        assert_eq!(hw.log.last(), Some(&Step::Verify(SILENT)));
    }
    #[test]
    fn temporary_modes_do_not_change_saved_preferences_and_restore_once() {
        let mut cfg = AppConfig::default();
        SILENT.save(&mut cfg);
        let mut modes = Modes {
            actual: Some(SILENT),
            temporary: None,
        };
        let mut hw = Mock::default();
        for target in [Office, Balanced, Custom] {
            modes
                .transition(
                    &mut cfg,
                    SILENT.select(target),
                    Origin::Automatic(8),
                    None,
                    &mut hw,
                )
                .unwrap();
            assert_eq!(Settings::saved(&cfg), SILENT);
            assert_eq!(modes.restore_for(8), Some(SILENT));
            assert!(modes.restore_for(9).is_none());
        }
        modes
            .transition(&mut cfg, SILENT, Origin::Restore(8), None, &mut hw)
            .unwrap();
        assert_eq!(modes.actual, Some(SILENT));
        assert!(modes.restore_for(8).is_none());
    }

    #[test]
    fn failed_restore_can_retry_until_the_owner_disconnects() {
        let mut cfg = AppConfig::default();
        SILENT.save(&mut cfg);
        let active = SILENT.select(Office);
        let mut modes = Modes {
            actual: Some(active),
            temporary: Some((8, SILENT)),
        };
        let mut hw = Mock::default();
        assert!(
            modes
                .transition(&mut cfg, SILENT, Origin::Disconnect(9), None, &mut hw)
                .is_err()
        );
        assert!(hw.log.is_empty());
        for origin in [Origin::Restore(8), Origin::Disconnect(8)] {
            assert_eq!(modes.restore_for(8), Some(SILENT));
            hw.fail = vec![hw.log.len() + 1];
            assert!(
                modes
                    .transition(&mut cfg, SILENT, origin, None, &mut hw)
                    .is_err()
            );
            assert_eq!(modes.actual, Some(active));
            assert_eq!(Settings::saved(&cfg), SILENT);
        }
        assert_eq!(modes.restore_for(8), None);
        let new = SILENT.select(Balanced);
        modes
            .transition(&mut cfg, new, Origin::Automatic(9), None, &mut hw)
            .unwrap();
        assert_eq!(modes.actual, Some(new));
        assert_eq!(Settings::saved(&cfg), SILENT);
    }

    #[test]
    fn manual_selection_ends_automation_and_survives_disconnect() {
        let mut cfg = AppConfig::default();
        let mut modes = Modes {
            actual: Some(SILENT.select(Office)),
            temporary: Some((8, SILENT)),
        };
        let target = SILENT.select(Balanced);
        let mut hw = Mock::default();
        modes
            .transition(&mut cfg, target, Origin::Manual, None, &mut hw)
            .unwrap();
        assert!(modes.restore_for(8).is_none());
        assert_eq!(modes.actual, Some(target));
        assert_eq!(Settings::saved(&cfg), target);
    }
}
