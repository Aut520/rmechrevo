// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use ksni::{
    MenuItem,
    menu::{CheckmarkItem, StandardItem, SubMenu},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Show,
    Mode(i32),
    Fan(bool),
    Quit,
    Restore,
    Sync(Status),
    Lost,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub mode: Option<i32>,
    pub fan: bool,
    pub online: bool,
}

#[derive(Clone)]
pub(crate) struct Tray {
    pub actions: Sender<Action>,
    pub status: Status,
    pub available: Arc<AtomicBool>,
    pub icon: ksni::Icon,
}

const MODES: [&str; 4] = ["狂暴", "均衡", "办公", "自定义"];

impl Tray {
    pub(crate) fn register(&self) -> Result<ksni::blocking::Handle<Self>, String> {
        use ksni::blocking::TrayMethods;
        let handle = self.clone().spawn().map_err(|err| format!("{err}"))?;
        self.available.store(true, Ordering::Release);
        Ok(handle)
    }

    fn send(&self, action: Action) {
        let _ = self.actions.send(action);
    }

    fn button(label: &str, action: Action) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |this: &mut Self| this.send(action)),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "rmechrevo".into()
    }
    fn title(&self) -> String {
        "RMechrevo".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.send(Action::Show);
    }
    fn watcher_online(&self) {
        self.available.store(true, Ordering::Release);
    }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        if self.available.swap(false, Ordering::AcqRel) {
            self.send(Action::Lost);
        }
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let selected = self.status.mode.and_then(|mode| usize::try_from(mode).ok());
        let current = if self.status.online {
            selected
                .and_then(|i| MODES.get(i))
                .copied()
                .unwrap_or("未知")
        } else {
            "未连接"
        };
        let modes = MODES
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let mode = index as i32;
                CheckmarkItem {
                    label: format!("{label}模式"),
                    enabled: self.status.online,
                    checked: selected == Some(index),
                    activate: Box::new(move |this: &mut Self| {
                        if this.status.online {
                            this.send(Action::Mode(mode));
                        }
                    }),
                    ..Default::default()
                }
                .into()
            })
            .collect();
        vec![
            Self::button("显示控制中心", Action::Show),
            // 部分托盘宿主在父项改名后会丢失子菜单，状态单独更新。
            StandardItem {
                label: format!("当前模式：{current}"),
                enabled: false,
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "切换性能模式".into(),
                submenu: modes,
                ..Default::default()
            }
            .into(),
            // 部分托盘宿主更新后会丢失原生勾选框，改用随回执更新的文字。
            StandardItem {
                label: match (self.status.online, self.status.fan) {
                    (false, _) => "暴风强冷：未连接",
                    (true, false) => "☐ 暴风强冷：已关闭",
                    (true, true) => "☑ 暴风强冷：已开启",
                }
                .into(),
                enabled: self.status.online,
                activate: Box::new(|this: &mut Self| {
                    if this.status.online {
                        this.send(Action::Fan(!this.status.fan));
                    }
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            Self::button("关闭界面（保持后台守护）", Action::Quit),
            Self::button("还原硬件并停止服务", Action::Restore),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;
    fn fixture() -> (Tray, std::sync::mpsc::Receiver<Action>) {
        let (actions, rx) = std::sync::mpsc::channel();
        (
            Tray {
                actions,
                status: Status {
                    mode: Some(0),
                    online: true,
                    fan: false,
                },
                available: Arc::new(AtomicBool::new(false)),
                icon: ksni::Icon {
                    width: 1,
                    height: 1,
                    data: vec![255; 4],
                },
            },
            rx,
        )
    }

    #[test]
    fn fan_indicator_tracks_confirmed_state_across_repeated_clicks() {
        let (mut tray, rx) = fixture();
        for expected in [true, false, true, false] {
            let MenuItem::Standard(fan) = &tray.menu()[3] else {
                panic!("强冷不能依赖桌面绘制复选框")
            };
            assert!(fan.enabled);
            assert_eq!(
                fan.label,
                if expected {
                    "☐ 暴风强冷：已关闭"
                } else {
                    "☑ 暴风强冷：已开启"
                }
            );
            (fan.activate)(&mut tray);
            assert_eq!(rx.try_recv(), Ok(Action::Fan(expected)));
            assert_ne!(tray.status.fan, expected);
            tray.status.fan = expected;
        }
        tray.status = Status::default();
        let MenuItem::Standard(fan) = &tray.menu()[3] else {
            panic!()
        };
        assert_eq!(fan.label, "暴风强冷：未连接");
        assert!(!fan.enabled);
        (fan.activate)(&mut tray);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn mode_changes_update_status_without_relabeling_the_submenu() {
        let (mut tray, rx) = fixture();
        let labels = [
            "当前模式：狂暴",
            "当前模式：均衡",
            "当前模式：办公",
            "当前模式：自定义",
        ];
        let mut current = 0;
        for desired in [1, 2, 0, 3, 1, 1, 0] {
            let menu = tray.menu();
            let MenuItem::SubMenu(group) = &menu[2] else {
                panic!()
            };
            assert_eq!(group.label, "切换性能模式");
            assert!(group.enabled);
            let MenuItem::Standard(status) = &menu[1] else {
                panic!()
            };
            assert!(!status.enabled);
            assert_eq!(status.label, labels[current]);
            assert_eq!(group.submenu.len(), 4);
            for (idx, item) in group.submenu.iter().enumerate() {
                let MenuItem::Checkmark(item) = item else {
                    panic!()
                };
                assert_eq!(item.checked, tray.status.mode == Some(idx as i32));
                if idx == desired {
                    (item.activate)(&mut tray);
                }
            }
            assert_eq!(rx.try_recv(), Ok(Action::Mode(desired as i32)));
            assert_eq!(tray.status.mode, Some(current as i32));
            tray.status.mode = Some(desired as i32);
            current = desired;
        }
    }

    #[test]
    fn mode_label_handles_missing_and_invalid_status() {
        let (mut tray, _) = fixture();
        for (online, mode, expected) in [
            (false, None, "当前模式：未连接"),
            (true, None, "当前模式：未知"),
            (true, Some(-1), "当前模式：未知"),
            (true, Some(4), "当前模式：未知"),
            (true, Some(1), "当前模式：均衡"),
        ] {
            tray.status.online = online;
            tray.status.mode = mode;
            let menu = tray.menu();
            let MenuItem::SubMenu(group) = &menu[2] else {
                panic!()
            };
            assert_eq!(group.label, "切换性能模式");
            assert!(group.enabled);
            let MenuItem::Standard(status) = &menu[1] else {
                panic!()
            };
            assert_eq!(status.label, expected);
        }
    }
}
