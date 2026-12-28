// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::{
    battery::{BatteryLimitMode, BatteryManager},
    config::AppConfig,
    drivers::{DriverManager, DriverStatus},
    ec::{EcInterface, registers::*},
    gpu_mode::{GpuModeManager, GpuOutputMode, RuntimePower},
    ipc::{IpcCommand, IpcEvent, PROTOCOL_VERSION},
    mode::{Modes, Origin, Settings},
    profile::{PerformanceMode, ProfileManager},
    rgb::{Lighting, RgbEffectMode, RgbKeyboard},
    sensors::HardwareSensors,
    switches::LaptopSwitches,
    tuning::TuningManager,
};

type Outcome<T> = Result<T, String>;

pub(crate) struct Device {
    cfg: AppConfig,
    modes: Modes,
    rgb: Option<Lighting>,
    power: RuntimePower,
    driver: DriverStatus,
    warnings: Vec<(&'static str, String)>,
}

impl Device {
    pub fn new() -> Self {
        let mut device = Self {
            cfg: AppConfig::load(),
            modes: Modes::default(),
            rgb: None,
            power: RuntimePower::On,
            driver: DriverManager::check_status(),
            warnings: Vec::new(),
        };
        device.reapply();
        device
    }
    pub fn flush(&self) -> Outcome<()> {
        self.cfg.save_if_dirty()
    }
    pub fn update_driver(&mut self) {
        let was_loaded = self.driver.acpi_call_loaded;
        self.driver = DriverManager::check_status();
        if self.driver.acpi_call_loaded != was_loaded {
            self.reapply();
        }
    }

    fn reapply(&mut self) {
        self.warnings.clear();
        if !self.driver.acpi_call_loaded {
            self.modes.actual = None;
            self.rgb = None;
            self.warnings
                .push(("硬件通道", "不可用，保存的参数尚未下发".into()));
            return;
        }
        let ec = EcInterface::new();
        if let Err(e) = ec.write(ADDR_AP_OEM, FLAG_AP_OEM_ONLINE) {
            self.warnings.push(("硬件通道", e));
            return;
        }
        let target = self.modes.target(&self.cfg);
        self.modes.actual = ProfileManager::new().read_mode();
        if let Err(err) = self
            .modes
            .change(&mut self.cfg, target, Origin::Startup, None)
        {
            self.warnings.push(("性能模式", err));
        }
        let rgb = Lighting::saved(&self.cfg);
        match RgbKeyboard::new().apply(rgb) {
            Ok(()) => self.rgb = Some(rgb),
            Err(err) => {
                self.rgb = None;
                self.warnings.push(("背光", err));
            }
        }
        for (label, res) in [
            ("Fn 键", LaptopSwitches::set_fn_lock(self.cfg.fn_lock)),
            ("Win 键", LaptopSwitches::set_win_lock(self.cfg.win_lock)),
            (
                "触控板",
                LaptopSwitches::set_touchpad_disabled(self.cfg.touchpad_disabled),
            ),
            (
                "电池",
                BatteryManager::set_limit(BatteryLimitMode::from_i32(self.cfg.battery_limit_mode))
                    .map(|_| ()),
            ),
        ] {
            if let Err(e) = res {
                self.warnings.push((label, e));
            }
        }
        for (label, message) in &self.warnings {
            crate::log_error!("配置恢复未完成：{label}：{message}");
        }
    }

    fn confirmed(&mut self, label: &str) {
        self.warnings.retain(|(key, _)| *key != label);
    }

    fn gpu_display(&self) -> (String, String, Option<String>) {
        let actual = GpuModeManager::detect_current_mode();
        let next = GpuModeManager::detect_nvram_mode();
        let pending =
            (actual != GpuOutputMode::Unknown && next != GpuOutputMode::Unknown && actual != next)
                .then(|| next.name().into());
        if actual == GpuOutputMode::Hybrid && self.power == RuntimePower::Off {
            return (
                "纯核显省电 (独显断电)".into(),
                "integrated_only".into(),
                pending,
            );
        }
        (actual.name().into(), actual.code().into(), pending)
    }

    fn power_unconfirmed(&self, mode: &str) -> bool {
        self.power == RuntimePower::Unknown
            || (self.power == RuntimePower::Off && mode != "integrated_only")
    }

    pub fn snapshot(&mut self, refresh: bool) -> IpcEvent {
        if refresh {
            self.update_driver();
        }
        let mut warnings: Vec<_> = self
            .warnings
            .iter()
            .map(|(label, msg)| format!("{label}：{msg}"))
            .collect();
        self.modes.actual = ProfileManager::new().read_mode();
        if self.modes.actual.is_none() {
            warnings.push("性能模式未确认".into());
        }
        let active = self.modes.actual;
        let expected = self.rgb.unwrap_or_else(|| Lighting::saved(&self.cfg));
        self.rgb = RgbKeyboard::new().read_controls(expected);
        let light = self.rgb.unwrap_or_else(|| {
            warnings.push("背光状态未确认".into());
            Lighting {
                enabled: false,
                ..expected
            }
        });
        let (r, g, b) = light.color;
        let limit = BatteryManager::read_limit();
        if limit.is_none() {
            warnings.push("充电上限未确认".into());
        }
        let (gpu_mode, gpu_mode_code, pending_gpu_mode) = self.gpu_display();
        IpcEvent::FullStatus {
            protocol_version: PROTOCOL_VERSION,
            sync_warnings: warnings,
            mode: active.map_or(-1, |v| v.mode.to_i32()),
            turbo_sub_mode: active.map_or(1, Settings::sub_mode),
            custom_mode_enabled: active.is_some_and(|v| v.mode == PerformanceMode::Custom),
            fan_boost: active.is_some_and(|v| v.fan),
            fn_lock: LaptopSwitches::get_fn_lock(),
            win_lock: LaptopSwitches::get_win_lock(),
            touchpad_disabled: LaptopSwitches::get_touchpad_disabled(),
            rgb_power: light.enabled,
            rgb_r: r,
            rgb_g: g,
            rgb_b: b,
            rgb_brightness: light.brightness,
            rgb_effect_mode: light.effect as i32,
            battery_limit_mode: limit.map_or(-1, |m| m.to_i32()),
            battery_info: BatteryManager::get_battery_info(limit),
            tuning: self.cfg.custom_tuning.clone(),
            gpu_mode,
            dgpu_power_unknown: self.power_unconfirmed(&gpu_mode_code),
            gpu_mode_code,
            pending_gpu_mode,
            driver_status: self.driver.clone(),
        }
    }

    fn active(&self) -> Outcome<Settings> {
        self.modes
            .actual
            .ok_or_else(|| "性能模式未确认，请刷新或重新加载驱动".into())
    }
    fn mode_event(&self, source: &str, result: String) -> Outcome<IpcEvent> {
        let active = self.active()?;
        Ok(IpcEvent::ModeChanged {
            success: true,
            mode: active.mode.to_i32(),
            mode_name: active.mode.name().into(),
            turbo_sub_mode: Some(active.sub_mode()),
            fan_boost: Some(active.fan),
            source: source.into(),
            result,
        })
    }
    fn select(&mut self, mode: PerformanceMode, origin: Origin, source: &str) -> Outcome<IpcEvent> {
        let current = self
            .modes
            .actual
            .unwrap_or_else(|| Settings::saved(&self.cfg));
        let mut target = current.select(mode);
        if origin == Origin::Manual && mode == current.mode && self.modes.actual.is_some() {
            target = current;
        }
        let result = self.modes.change(&mut self.cfg, target, origin, None)?;
        if origin == Origin::Manual {
            self.confirmed("性能模式");
        }
        self.mode_event(source, result)
    }
    pub fn hotkey(&mut self) -> Outcome<IpcEvent> {
        self.modes.actual = ProfileManager::new().read_mode();
        self.select(self.active()?.mode.next(), Origin::Manual, "机身物理按键")
    }
    pub fn disconnect(&mut self, owner: u64) -> Outcome<Option<IpcEvent>> {
        self.restore_temporary(owner, Origin::Disconnect(owner))
    }
    fn restore_temporary(&mut self, owner: u64, origin: Origin) -> Outcome<Option<IpcEvent>> {
        let Some(target) = self.modes.restore_for(owner) else {
            return Ok(None);
        };
        let msg = self.modes.change(&mut self.cfg, target, origin, None)?;
        self.mode_event("恢复自动切换前状态", msg).map(Some)
    }

    fn lighting(&mut self, cmd: IpcCommand) -> Outcome<IpcEvent> {
        let mut next = self.rgb.unwrap_or_else(|| Lighting::saved(&self.cfg));
        let label = match cmd {
            IpcCommand::SetRgbPower { enabled } => {
                if enabled {
                    next.enable();
                } else {
                    next.enabled = false;
                }
                "电源"
            }
            IpcCommand::SetRgbColor { r, g, b } => {
                next.enable();
                next.color = (r, g, b);
                if next.effect == RgbEffectMode::Rainbow {
                    next.effect = RgbEffectMode::Static;
                }
                "颜色"
            }
            IpcCommand::SetRgbBrightness { percent } if percent <= 100 => {
                next.brightness = percent;
                next.enabled = percent != 0;
                "亮度"
            }
            IpcCommand::SetRgbEffect { effect_mode } if (0..=2).contains(&effect_mode) => {
                next.enable();
                next.effect = RgbEffectMode::from_i32(effect_mode);
                "灯效"
            }
            _ => return Err("背光参数无效".into()),
        };
        let hw = RgbKeyboard::new();
        if let Err(e) = hw.apply(next) {
            if let Some(previous) = self.rgb {
                if let Err(re) = hw.apply(previous) {
                    self.rgb = None;
                    return Err(format!("{e}；恢复原背光失败：{re}"));
                }
            }
            return Err(e);
        }
        self.rgb = Some(next);
        self.confirmed("背光");
        next.save(&mut self.cfg);
        self.cfg.mark_dirty();
        let (r, g, b) = next.color;
        Ok(IpcEvent::RgbChanged {
            success: true,
            enabled: next.enabled,
            r,
            g,
            b,
            brightness: next.brightness,
            effect_mode: next.effect as i32,
            message: format!("背光{label}已更新"),
        })
    }
    fn change_switch(&mut self, name: &str, state: bool) -> Outcome<IpcEvent> {
        let (label, field) = match name {
            "fn_lock" => {
                LaptopSwitches::set_fn_lock(state)?;
                ("Fn 键", &mut self.cfg.fn_lock)
            }
            "win_lock" => {
                LaptopSwitches::set_win_lock(state)?;
                ("Win 键", &mut self.cfg.win_lock)
            }
            "touchpad_disabled" => {
                LaptopSwitches::set_touchpad_disabled(state)?;
                ("触控板", &mut self.cfg.touchpad_disabled)
            }
            _ => return Err("未知开关".into()),
        };
        *field = state;
        self.confirmed(label);
        self.cfg.mark_dirty();
        Ok(IpcEvent::SwitchChanged {
            success: true,
            switch_name: name.into(),
            state,
            message: "硬件开关已更新".into(),
        })
    }
    fn gpu_result(&self, message: String) -> IpcEvent {
        let (current_mode, gpu_mode_code, pending_gpu_mode) = self.gpu_display();
        IpcEvent::GpuModeResult {
            success: true,
            current_mode,
            dgpu_power_unknown: self.power_unconfirmed(&gpu_mode_code),
            gpu_mode_code,
            pending_gpu_mode,
            message,
        }
    }
    pub fn execute(&mut self, owner: u64, cmd: IpcCommand) -> Outcome<Vec<IpcEvent>> {
        use IpcCommand::*;
        let mut events = vec![];
        let event = match cmd {
            GetStatus => self.snapshot(true),
            GetFanSpeeds => {
                let (cpu, gpu) = HardwareSensors::read_ec_fans();
                IpcEvent::FanSpeeds { cpu, gpu }
            }
            SetMode { mode } => self.select(
                PerformanceMode::try_from_i32(mode).ok_or("无效的性能模式")?,
                Origin::Manual,
                "桌面控制台面板",
            )?,
            SetCustomMode { enabled } => self.select(
                if enabled {
                    PerformanceMode::Custom
                } else {
                    PerformanceMode::Balanced
                },
                Origin::Manual,
                "桌面控制台面板",
            )?,
            SetAutomaticMode { mode: Some(mode) } => self.select(
                PerformanceMode::try_from_i32(mode).ok_or("无效的自动模式")?,
                Origin::Automatic(owner),
                "自动切换",
            )?,
            SetAutomaticMode { mode: None } => {
                match self.restore_temporary(owner, Origin::Restore(owner))? {
                    Some(event) => event,
                    None => self.mode_event("自动切换已结束", "保持当前手动模式".into())?,
                }
            }
            SetCustomTuning { config } => {
                config.validate()?;
                let target = Settings {
                    mode: PerformanceMode::Custom,
                    silent: false,
                    fan: false,
                };
                let message = self.modes.change(
                    &mut self.cfg,
                    target,
                    Origin::Manual,
                    Some(config.clone()),
                )?;
                self.confirmed("性能模式");
                events.push(self.mode_event("自定义模式", message.clone())?);
                IpcEvent::TuningResult {
                    success: true,
                    config: Some(config),
                    message,
                }
            }
            SetFanBoost { enabled } => {
                let mut target = self.active()?;
                target.fan = enabled;
                let msg = self
                    .modes
                    .change(&mut self.cfg, target, Origin::Adjust, None)?;
                IpcEvent::FanBoostChanged {
                    success: true,
                    enabled,
                    message: msg,
                }
            }
            SetSilentTurbo { enabled } => {
                return self.execute(
                    owner,
                    SetTurboSubMode {
                        sub_mode: i32::from(!enabled),
                    },
                );
            }
            SetTurboSubMode { sub_mode } => {
                let mut target = self.active()?;
                if target.mode != PerformanceMode::Rage || !(0..=1).contains(&sub_mode) {
                    return Err("仅狂暴模式可调整子模式".into());
                }
                target.silent = sub_mode == 0;
                let message = self
                    .modes
                    .change(&mut self.cfg, target, Origin::Adjust, None)?;
                IpcEvent::TurboSubModeChanged {
                    success: true,
                    sub_mode,
                    message,
                }
            }
            SetRgbPower { .. }
            | SetRgbColor { .. }
            | SetRgbBrightness { .. }
            | SetRgbEffect { .. } => self.lighting(cmd)?,
            SetBatteryLimit { mode } => {
                let m = BatteryLimitMode::try_from_i32(mode).ok_or("无效的电池养护模式")?;
                let old = BatteryManager::read_limit();
                let message = BatteryManager::set_limit(m).map_err(|e| {
                    if let Some(previous) = old {
                        if let Err(re) = BatteryManager::set_limit(previous) {
                            return format!("{e}；限充还原失败：{re}");
                        }
                    }
                    e
                })?;
                self.confirmed("电池");
                self.cfg.battery_limit_mode = mode;
                self.cfg.mark_dirty();
                IpcEvent::BatteryLimitChanged {
                    success: true,
                    mode,
                    mode_name: m.name().into(),
                    message,
                    battery_info: BatteryManager::get_battery_info(Some(m)),
                }
            }
            SetFnLock { enabled } => self.change_switch("fn_lock", enabled)?,
            SetWinLock { locked } => self.change_switch("win_lock", locked)?,
            SetTouchpadDisable { disabled } => self.change_switch("touchpad_disabled", disabled)?,
            SwitchGpuMode { to_direct } => {
                if GpuModeManager::detect_current_mode() == GpuOutputMode::Unknown {
                    return Err("显示拓扑未确认，不更改下次启动设置".into());
                }
                let msg = GpuModeManager::switch_mode(if to_direct {
                    GpuOutputMode::Direct
                } else {
                    GpuOutputMode::Hybrid
                })?;
                self.gpu_result(msg)
            }
            SetDgpuRuntimePower { power_on } => {
                let msg = GpuModeManager::set_dgpu_runtime_power(power_on, &mut self.power)?;
                self.gpu_result(msg)
            }
            InstallDrivers => {
                let mut message = DriverManager::install_and_setup()?;
                self.driver = DriverManager::check_status();
                self.reapply();
                if !self.warnings.is_empty() {
                    message.push_str("；部分配置恢复失败，请查看系统管理");
                }
                events.push(self.snapshot(false));
                IpcEvent::DriverInstallResult {
                    success: true,
                    message,
                    status: self.driver.clone(),
                }
            }
            WakeupGui => IpcEvent::WakeupRequested,
            ExitAndRestoreHardware => return Err("退出只由守护主循环处理".into()),
        };
        events.push(event);
        Ok(events)
    }

    pub fn restore_hardware_independent_mode(&mut self) -> Outcome<()> {
        let profile = ProfileManager::new();
        let tuning = TuningManager::new();
        let mut errors = Vec::new();
        let mut record = |step: &str, result: Outcome<()>| {
            if let Err(e) = result {
                errors.push(format!("{step}: {e}"));
            }
        };
        record("保存配置", self.flush());
        record("静音狂暴", tuning.set_silent_turbo(false));
        record("自定义", tuning.enable_custom_mode(false));
        record("强冷", profile.set_boost_flag(false));
        record(
            "均衡",
            profile.apply_mode(PerformanceMode::Balanced).map(|_| ()),
        );
        record("Win 键", LaptopSwitches::force_unlock_win_key());
        record("触控板", LaptopSwitches::set_touchpad_disabled(false));
        record("Fn 键", LaptopSwitches::set_fn_lock(false));
        if self.power != RuntimePower::On {
            record(
                "独显供电",
                GpuModeManager::set_dgpu_runtime_power(true, &mut self.power).map(|_| ()),
            );
        }
        record(
            "EC 脱机",
            EcInterface::new().write(ADDR_AP_OEM, FLAG_AP_OEM_OFFLINE),
        );
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
}
