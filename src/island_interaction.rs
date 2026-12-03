//! Edge-bound liquid feedback. The existing native positioning and drag state
//! machine keep ownership of monitor selection, snapping and saved placement.
use crate::{
    anim::{smoothstep, Spring},
    model::Dock,
};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenMode {
    #[default]
    Hover,
    Click,
    Always,
}
impl OpenMode {
    pub const ALL: [Self; 3] = [Self::Hover, Self::Click, Self::Always];
    pub fn label(self) -> &'static str {
        match self {
            Self::Hover => crate::tr!("悬停展开", "Hover to open"),
            Self::Click => crate::tr!("点击展开", "Click to open"),
            Self::Always => crate::tr!("保持展开", "Keep open"),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: OpenMode,
    pub liquid_drag: bool,
    pub press_feedback: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            mode: OpenMode::Hover,
            liquid_drag: true,
            press_feedback: true,
        }
    }
}
impl Config {
    fn load() -> Self {
        std::fs::read(crate::model::config_dir().join("island-interaction.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<(), String> {
        let directory = crate::model::config_dir();
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        crate::model::atomic_write(
            &directory.join("island-interaction.json"),
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
}
pub struct State {
    pub config: Config,
    pub paused: bool,
    pub manual_open: bool,
    last_grip_click: Option<(f64, Pos2)>,
    gap: Spring,
    connected: bool,
    detached_at: f64,
    dock: Dock,
    pub press: f32,
    pub message: String,
}
impl Default for State {
    fn default() -> Self {
        Self::new(Config::load())
    }
}
impl State {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            paused: false,
            manual_open: false,
            last_grip_click: None,
            gap: Spring::new(0., 270., 0.67),
            connected: true,
            detached_at: f64::NEG_INFINITY,
            dock: Dock::Top,
            press: 0.,
            message: String::new(),
        }
    }
}
impl State {
    pub fn set_mode(&mut self, mode: OpenMode, open: bool) {
        self.config.mode = mode;
        self.paused = false;
        self.manual_open = open;
        self.save();
    }
    pub fn save(&mut self) {
        self.message = self
            .config
            .save()
            .err()
            .map(|e| crate::tr!("设置未保存：{e}", "Settings not saved: {e}";))
            .unwrap_or_default();
    }
    pub fn wants_open(&self, hover: bool) -> bool {
        match self.config.mode {
            OpenMode::Hover => hover && !self.paused,
            OpenMode::Click => self.manual_open && !self.paused,
            OpenMode::Always => !self.paused,
        }
    }
    pub fn pause(&mut self) {
        self.paused = true;
        self.manual_open = false;
    }
    /// Egui's global click count also includes preceding clicks on playback
    /// controls. Track this gesture on the grip itself to avoid cross-control
    /// double/triple clicks changing the island's open state.
    pub fn grip_clicked(&mut self, t: f64, point: Pos2) -> bool {
        let pair = self
            .last_grip_click
            .is_some_and(|(at, p)| t >= at && t - at < 0.35 && p.distance(point) < 12.);
        self.last_grip_click = if pair { None } else { Some((t, point)) };
        pair
    }
    pub fn resume(&mut self) {
        self.paused = false;
        self.manual_open = true;
    }
    pub fn gap(&self) -> f32 {
        self.gap.pos.max(0.).min(54.)
    }
    pub fn offset(&self, dock: Dock) -> Vec2 {
        inward(dock) * self.gap()
    }
    pub fn reset_drag(&mut self) {
        self.gap.snap(0.);
        self.connected = true;
        self.detached_at = f64::NEG_INFINITY;
    }
    pub fn update(
        &mut self,
        dock: Dock,
        distance: f32,
        held: bool,
        t: f64,
        dt: f32,
        animations: bool,
    ) {
        if !self.config.liquid_drag || !animations {
            self.reset_drag();
            return;
        }
        if self.dock != dock {
            self.reset_drag();
            self.dock = dock;
        }
        self.gap.target = if held {
            (distance.max(0.) * 0.42).min(48.)
        } else {
            0.
        };
        self.gap.step(dt);
        if self.connected && self.gap() > 34. {
            self.connected = false;
            self.detached_at = t;
        } else if !self.connected && self.gap() < 16. {
            self.connected = true;
        }
        if !held && self.gap.settled(1.) {
            self.reset_drag();
        }
    }
    pub fn animating(&self, t: f64) -> bool {
        !self.gap.settled(1.)
            || (0.0..0.52).contains(&(t - self.detached_at))
            || (self.press > 0.002 && self.press < 0.998)
    }
    pub fn paint(
        &self,
        painter: &egui::Painter,
        win: Rect,
        body: Rect,
        dock: Dock,
        color: Color32,
        t: f64,
    ) -> Option<Rect> {
        let gap = self.gap();
        if gap < 0.3 {
            return None;
        }
        let normal = inward(dock);
        let along = Vec2::new(-normal.y, normal.x);
        let anchor = match dock {
            Dock::Top => Pos2::new(body.center().x, win.top()),
            Dock::Bottom => Pos2::new(body.center().x, win.bottom()),
            Dock::Left => Pos2::new(win.left(), body.center().y),
            Dock::Right => Pos2::new(win.right(), body.center().y),
        };
        let end = match dock {
            Dock::Top => body.center_top(),
            Dock::Bottom => body.center_bottom(),
            Dock::Left => body.left_center(),
            Dock::Right => body.right_center(),
        };
        let length = (end - anchor).dot(normal).max(0.);
        let mut bounds = Rect::NOTHING;
        if self.connected {
            let base = if dock.is_side() {
                body.height()
            } else {
                body.width()
            };
            let mouth = (base * 0.16).clamp(9., 26.);
            let neck = (mouth * (1. - smoothstep(8., 38., gap)) * 0.48).max(1.4);
            let mut mesh = egui::Mesh::default();
            for i in 0..=20 {
                let u = i as f32 / 20.;
                let half = neck + (mouth - neck) * (2. * u - 1.).abs().powf(2.3);
                let center = anchor + normal * (length * u);
                for side in [-1., 1.] {
                    let p = center + along * (half * side);
                    mesh.colored_vertex(p, color);
                    bounds.extend_with(p);
                }
                if i > 0 {
                    let n = (i * 2) as u32;
                    mesh.add_triangle(n - 2, n - 1, n);
                    mesh.add_triangle(n - 1, n + 1, n);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        } else {
            let age = (t - self.detached_at) as f32;
            if (0.0..0.52).contains(&age) {
                let u = age / 0.52;
                let r = 4.3 * (1. - u);
                let p = anchor + normal * (6. + u * 15.);
                painter.circle_filled(p, r, color);
                bounds = Rect::from_center_size(p, Vec2::splat(r * 2.));
            }
        }
        bounds.is_positive().then_some(bounds.expand(2.))
    }
}
pub fn inward(dock: Dock) -> Vec2 {
    match dock {
        Dock::Top => Vec2::Y,
        Dock::Bottom => -Vec2::Y,
        Dock::Left => Vec2::X,
        Dock::Right => -Vec2::X,
    }
}

/// Apply press feedback only to the mascot shapes drawn in this frame. Bitmap
/// expressions and custom mascot meshes keep their texture coordinates.
pub fn press_shapes(
    ctx: &egui::Context,
    layer: egui::LayerId,
    from: usize,
    to: usize,
    center: Pos2,
    amount: f32,
) {
    if amount < 0.002 {
        return;
    }
    let point = |p: Pos2| {
        let v = p - center;
        center
            + Vec2::new(
                v.x * (1. + 0.13 * amount) + v.y * 0.08 * amount,
                v.y * (1. - 0.19 * amount) + 1.6 * amount,
            )
    };
    fn deform(s: &mut egui::Shape, point: &impl Fn(Pos2) -> Pos2, a: f32) {
        match s {
            egui::Shape::Vec(shapes) => {
                for s in shapes {
                    deform(s, point, a)
                }
            }
            egui::Shape::Mesh(mesh) => {
                for v in &mut std::sync::Arc::make_mut(mesh).vertices {
                    v.pos = point(v.pos)
                }
            }
            egui::Shape::Path(path) => {
                for p in &mut path.points {
                    *p = point(*p)
                }
            }
            egui::Shape::Circle(circle) => {
                let c = circle.clone();
                *s = egui::Shape::Ellipse(egui::epaint::EllipseShape {
                    center: point(c.center),
                    radius: Vec2::new(c.radius * (1. + 0.13 * a), c.radius * (1. - 0.19 * a)),
                    fill: c.fill,
                    stroke: c.stroke,
                });
            }
            egui::Shape::Ellipse(ellipse) => {
                ellipse.center = point(ellipse.center);
                ellipse.radius.x *= 1. + 0.13 * a;
                ellipse.radius.y *= 1. - 0.19 * a;
            }
            egui::Shape::LineSegment { points, .. } => {
                for p in points {
                    *p = point(*p)
                }
            }
            egui::Shape::Rect(rect) => {
                rect.rect = Rect::from_two_pos(point(rect.rect.min), point(rect.rect.max));
            }
            egui::Shape::Text(text) => text.pos = point(text.pos),
            _ => {}
        }
    }
    ctx.graphics_mut(|graphics| {
        if let Some(list) = graphics.get_mut(layer) {
            for i in from..to {
                list.mutate_shape(egui::layers::ShapeIdx(i), |entry| {
                    deform(&mut entry.shape, &point, amount)
                });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn liquid_stretches_detaches_returns_and_stops_refreshing() {
        let mut s = State::new(Config::default());
        for i in 0..180 {
            s.update(Dock::Top, 140., true, i as f64 / 60., 1. / 60., true);
        }
        assert!(s.gap() > 34. && !s.connected);
        for i in 180..420 {
            s.update(Dock::Top, 0., false, i as f64 / 60., 1. / 60., true);
        }
        assert_eq!(s.gap(), 0.);
        assert!(!s.animating(8.));
    }
    #[test]
    fn liquid_respects_all_edges_disable_and_system_animation_preference() {
        for dock in Dock::ALL {
            for distance in [50., 140.] {
                for (liquid_drag, animations) in [(true, false), (false, true)] {
                    let mut s = State::new(Config::default());
                    for i in 0..40 {
                        s.update(dock, distance, true, i as f64 / 60., 1. / 60., true);
                    }
                    assert!(s.offset(dock).dot(inward(dock)) > 5.);
                    assert_eq!(s.connected, distance < 100.);
                    s.config.liquid_drag = liquid_drag;
                    s.update(dock, distance, true, 1., 1. / 60., animations);
                    assert_eq!(s.gap(), 0.);
                    assert_eq!(s.offset(dock), Vec2::ZERO);
                    assert!(!s.animating(1.));
                    let ctx = egui::Context::default();
                    let output = ctx.run(egui::RawInput::default(), |ctx| {
                        let painter = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::new("disabled-liquid"),
                        ));
                        assert!(s.paint(
                            &painter,
                            Rect::from_min_size(Pos2::ZERO, Vec2::splat(512.)),
                            Rect::from_min_size(Pos2::new(100., 100.), Vec2::new(160., 80.)),
                            dock,
                            Color32::BLACK,
                            1.,
                        ).is_none());
                    });
                    assert!(output.shapes.is_empty(),
                        "{dock:?}: distance={distance}, liquid_drag={liquid_drag}, animations={animations}");
                }
            }
        }
    }
    #[test]
    fn open_modes_do_not_override_explicit_pause() {
        let mut s = State::new(Config::default());
        assert!(s.wants_open(true));
        s.config.mode = OpenMode::Click;
        assert!(!s.wants_open(true));
        s.resume();
        assert!(s.wants_open(false));
        s.pause();
        assert!(!s.wants_open(true));
        s.config.mode = OpenMode::Always;
        assert!(!s.wants_open(false));
        s.resume();
        assert!(s.wants_open(false));
    }
}
