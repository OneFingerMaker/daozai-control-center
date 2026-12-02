//! 控制中心复用原性能采样器和一分钟历史，选择只影响此页的显示。
use crate::{
    app::App,
    paint::{Card, H},
    performance::Reading,
    system_controls::View,
    theme::{self, W},
};
use eframe::egui::Color32;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum Graph {
    Cpu = 1,
    Memory = 2,
    Disk = 4,
}
impl Graph {
    const ALL: [Self; 3] = [Self::Cpu, Self::Memory, Self::Disk];
    fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => crate::tr!("内存", "Memory"),
            Self::Disk => crate::tr!("磁盘活动率", "Disk active"),
        }
    }
    fn read(self, r: &Reading) -> Option<f32> {
        let value = match self {
            Self::Cpu => r.cpu,
            Self::Memory => r.ram(),
            Self::Disk => r.disk_active,
        };
        value.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0))
    }
    fn color(self) -> Color32 {
        match self {
            Self::Cpu => Color32::from_rgb(99, 218, 207),
            Self::Memory => Color32::from_rgb(233, 189, 117),
            Self::Disk => Color32::from_rgb(240, 146, 170),
        }
    }
}
impl App {
    pub(crate) fn control_graphs_visible(&self) -> bool {
        self.control_center_open
            && self.open
            && self.controls.view == View::Metrics
            && self.settings.control_graphs & 7 != 0
    }
    pub(crate) fn control_metrics(&mut self, c: &Card) {
        for (i, graph) in Graph::ALL.into_iter().enumerate() {
            let bit = graph as u8;
            let on = self.settings.control_graphs & bit != 0;
            let x = 43.0 + i as f32 * 113.0;
            let response = c.hit(x, 40.0, 107.0, 25.0, ("control-graph-toggle", bit));
            c.fill(
                x,
                40.0,
                107.0,
                25.0,
                7.0,
                Color32::from_white_alpha(if on { 35 } else { 15 }),
            );
            c.text(
                x + 8.0,
                57.0,
                if on { "☑" } else { "□" },
                12.0,
                W::Regular,
                if on { graph.color() } else { theme::GRAY },
                H::Left,
            );
            c.text(
                x + 27.0,
                57.0,
                graph.label(),
                10.5,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            if response.clicked() && c.live {
                self.settings.control_graphs ^= bit;
                self.settings.save();
            }
        }
        let selected: Vec<_> = Graph::ALL
            .into_iter()
            .filter(|g| self.settings.control_graphs & (*g as u8) != 0)
            .collect();
        if selected.is_empty() {
            c.text(
                209.5,
                153.0,
                crate::tr!(
                    "勾选上方指标显示折线图",
                    "Select metrics above to show charts"
                ),
                13.0,
                W::Regular,
                theme::GRAY,
                H::Center,
            );
            c.text(
                209.5,
                179.0,
                crate::tr!("全部取消即可隐藏曲线", "Deselect all to hide charts"),
                11.0,
                W::Regular,
                theme::GRAY,
                H::Center,
            );
            return;
        }
        let fresh = self.performance.history.back().is_some_and(|(at, _)| {
            Instant::now().saturating_duration_since(*at) < Duration::from_secs(3)
        });
        for (row, graph) in selected.into_iter().enumerate() {
            let y = 78.0 + row as f32 * 78.0;
            let card = c.clipped(43.0, y, 333.0, 72.0);
            card.fill(43.0, y, 333.0, 72.0, 9.0, Color32::from_white_alpha(12));
            card.text(
                53.0,
                y + 18.0,
                graph.label(),
                11.0,
                W::Semibold,
                theme::WHITE,
                H::Left,
            );
            let value = if fresh {
                self.performance
                    .smooth_latest(|r| graph.read(r), Instant::now())
            } else {
                None
            };
            let text = value
                .map(|v| format!("{v:.0}%"))
                .unwrap_or_else(|| "—".into());
            card.text(
                366.0,
                y + 18.0,
                &text,
                12.0,
                W::Bold,
                graph.color(),
                H::Right,
            );
            for fraction in [0.0, 0.5, 1.0] {
                card.seg(
                    (53.0, y + 28.0 + 29.0 * fraction),
                    (366.0, y + 28.0 + 29.0 * fraction),
                    0.5,
                    Color32::from_white_alpha(22),
                );
            }
            self.plot(
                &card,
                |r| graph.read(r),
                [53.0, y + 28.0, 313.0, 29.0],
                60.0,
                100.0,
                graph.color(),
                1.3,
                0.09,
                false,
                false,
            );
            if value.is_none() {
                card.text(
                    209.5,
                    y + 48.0,
                    crate::tr!("等待可用数据", "Waiting for data"),
                    10.0,
                    W::Regular,
                    theme::GRAY,
                    H::Center,
                );
            }
            card.text(
                53.0,
                y + 68.0,
                crate::tr!("60 秒前", "60s ago"),
                9.0,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            card.text(
                366.0,
                y + 68.0,
                crate::tr!("现在", "Now"),
                9.0,
                W::Regular,
                theme::GRAY,
                H::Right,
            );
            c.hit(43.0, y, 333.0, 72.0, ("control-graph", graph as u8))
                .on_hover_text(match graph {
                    Graph::Disk => crate::tr!(
                        "所有物理磁盘的汇总活动时间百分比",
                        "Aggregate physical disk active time percentage"
                    ),
                    _ => crate::tr!(
                        "每秒采样，显示最近一分钟；缺失数据保留断点",
                        "Samples every second; last minute; gaps remain visible"
                    ),
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_samples_blend_without_modifying_history_or_filling_missing_data() {
        let now = Instant::now();
        let mut monitor = crate::performance::Monitor::default();
        monitor.received_at = Some(now);
        monitor.history.push_back((
            now - Duration::from_secs(1),
            Reading {
                cpu: Some(10.),
                ..Default::default()
            },
        ));
        monitor.history.push_back((
            now,
            Reading {
                cpu: Some(90.),
                ..Default::default()
            },
        ));
        assert_eq!(monitor.smooth_latest(|r| r.cpu, now), Some(10.));
        assert_eq!(
            monitor.smooth_latest(|r| r.cpu, now + Duration::from_millis(125)),
            Some(50.)
        );
        assert_eq!(
            monitor.smooth_latest(|r| r.cpu, now + Duration::from_millis(250)),
            Some(90.)
        );
        assert_eq!(monitor.history.back().unwrap().1.cpu, Some(90.));
        monitor.history.back_mut().unwrap().1.cpu = None;
        assert_eq!(monitor.smooth_latest(|r| r.cpu, now), None);
        monitor.history.back_mut().unwrap().1.cpu = Some(90.);
        monitor.history.front_mut().unwrap().0 = now - Duration::from_secs(4);
        assert_eq!(
            monitor.smooth_latest(|r| r.cpu, now),
            Some(90.),
            "do not bridge a sampling gap"
        );
    }
    #[test]
    fn charts_use_percentages_and_preserve_unavailable_data() {
        let mut r = Reading {
            cpu: Some(25.0),
            memory: Some((4, 8)),
            disk_active: Some(70.0),
            disk: [Some(999999.0), Some(999999.0)],
            ..Default::default()
        };
        assert_eq!(Graph::Cpu.read(&r), Some(25.0));
        assert_eq!(Graph::Memory.read(&r), Some(50.0));
        assert_eq!(Graph::Disk.read(&r), Some(70.0));
        r.cpu = Some(f32::NAN);
        r.memory = Some((1, 0));
        r.disk_active = None;
        assert_eq!(Graph::Cpu.read(&r), None);
        assert_eq!(Graph::Memory.read(&r), None);
        assert_eq!(Graph::Disk.read(&r), None);
    }
}
