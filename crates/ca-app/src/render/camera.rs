//! Orbit camera: yaw/pitch rotation around a target, cartesian panning, exponential zoom.
//!
//! Conventions: right-handed, +Y up. `yaw = 0, pitch = 0` places the eye on +Z looking
//! toward -Z, i.e. the "Front (XY)" view. wgpu clip-space depth is `0..1`.

use glam::camera::rh::proj::directx::perspective; // NDC: y up, z in 0..1 (wgpu)
use glam::camera::rh::view::look_at_mat4;
use glam::{Mat4, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

/// The Top preset stops just short of the pole.
const TOP_PITCH: f32 = FRAC_PI_2 - 0.001;
const MIN_DISTANCE: f32 = 0.5;
const MAX_DISTANCE: f32 = 50_000.0;
/// Zoom factor per scroll "notch": `distance *= exp(-notches * ZOOM_RATE)`.
const ZOOM_RATE: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewPreset {
    Isometric,
    /// Looking along -Z at the XY plane.
    Front,
    /// Looking down -Y at the XZ plane.
    Top,
    /// Looking along -X at the ZY plane.
    Side,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
    pub aspect: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
}

impl Default for Camera {
    fn default() -> Self {
        let mut c = Self {
            target: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            distance: 100.0,
            fov_y: 45f32.to_radians(),
            aspect: 16.0 / 9.0,
        };
        c.apply_preset(ViewPreset::Isometric);
        c
    }
}

impl Camera {
    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + self.distance * Vec3::new(cp * sy, sp, cp * cy)
    }

    /// World-space direction of screen-up (unit length). It is the eye's path as the pitch
    /// grows, so it stays well-defined at the poles and turns upside down past them.
    pub fn up(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(-sp * sy, cp, -sp * cy)
    }

    pub fn view(&self) -> Mat4 {
        look_at_mat4(self.eye(), self.target, self.up())
    }

    pub fn projection(&self) -> Mat4 {
        let near = (self.distance * 0.01).max(0.05);
        let far = self.distance * 10.0 + 10_000.0;
        perspective(self.fov_y, self.aspect.max(1e-3), near, far)
    }

    pub fn view_proj(&self) -> Mat4 {
        self.projection() * self.view()
    }

    pub fn uniform(&self) -> CameraUniform {
        CameraUniform {
            view_proj: self.view_proj().to_cols_array_2d(),
            eye: self.eye().extend(1.0).to_array(),
        }
    }

    pub fn set_aspect(&mut self, width: u32, height: u32) {
        if height > 0 {
            self.aspect = width as f32 / height as f32;
        }
    }

    /// Rotates by a pixel drag; dragging right turns the scene right.
    pub fn orbit(&mut self, dx_px: f32, dy_px: f32, radians_per_px: f32) {
        // Upside down, a drag to the right must still turn the scene to the right.
        let flip = if self.pitch.cos() < 0.0 { -1.0 } else { 1.0 };
        self.yaw -= flip * dx_px * radians_per_px;
        // Pitch goes all the way around, so the scene can be turned upside down.
        let pitch = self.pitch + dy_px * radians_per_px;
        self.pitch = (pitch + PI).rem_euclid(TAU) - PI;
    }

    /// Pans in the view plane so the scene follows the cursor.
    pub fn pan(&mut self, dx_px: f32, dy_px: f32, viewport_height_px: f32) {
        if viewport_height_px <= 0.0 {
            return;
        }
        let world_per_px = 2.0 * self.distance * (self.fov_y * 0.5).tan() / viewport_height_px;
        let forward = (self.target - self.eye()).normalize_or_zero();
        let up = self.up();
        let right = forward.cross(up);
        self.target += (-dx_px * right + dy_px * up) * world_per_px;
    }

    /// Exponential zoom; positive `notches` move closer.
    pub fn zoom(&mut self, notches: f32) {
        self.distance =
            (self.distance * (-notches * ZOOM_RATE).exp()).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }

    pub fn apply_preset(&mut self, preset: ViewPreset) {
        let (yaw, pitch) = match preset {
            ViewPreset::Isometric => (FRAC_PI_4, (1.0f32 / 2.0f32.sqrt()).atan()),
            ViewPreset::Front => (0.0, 0.0),
            ViewPreset::Top => (0.0, TOP_PITCH),
            ViewPreset::Side => (FRAC_PI_2, 0.0),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Centers on the origin and backs off far enough to see a lattice of `extent` cells.
    pub fn frame(&mut self, extent: Vec3) {
        self.target = Vec3::ZERO;
        let radius = extent.length() * 0.5;
        self.distance = (radius / (self.fov_y * 0.5).sin() * 1.1).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn presets_look_along_expected_axes() {
        let mut c = Camera {
            distance: 10.0,
            ..Camera::default()
        };
        c.apply_preset(ViewPreset::Front);
        assert!(close(c.eye(), Vec3::new(0.0, 0.0, 10.0)));
        c.apply_preset(ViewPreset::Side);
        assert!(close(c.eye(), Vec3::new(10.0, 0.0, 0.0)));
        c.apply_preset(ViewPreset::Top);
        // Pitch stops just short of the pole to keep the up vector well-defined.
        assert!((c.eye() - Vec3::new(0.0, 10.0, 0.0)).length() < 0.05);
        c.apply_preset(ViewPreset::Isometric);
        let e = c.eye().normalize();
        assert!((e.x - e.z).abs() < 1e-4 && e.x > 0.0 && e.y > 0.0);
        // True isometric: the eye direction makes equal angles with all three axes.
        assert!((e.x - e.y).abs() < 1e-3);
    }

    #[test]
    fn up_follows_the_pitch() {
        let mut c = Camera::default();
        c.apply_preset(ViewPreset::Front);
        assert!(close(c.up(), Vec3::Y));
        c.pitch = TOP_PITCH;
        c.yaw = 0.0;
        let up = c.up();
        assert!(
            up.y < 0.05 && up.z < -0.99,
            "top view points up the screen toward -Z: {up}"
        );
    }

    #[test]
    fn front_view_maps_x_right_and_y_up() {
        let mut c = Camera {
            distance: 10.0,
            aspect: 1.0,
            ..Camera::default()
        };
        c.apply_preset(ViewPreset::Front);
        let vp = c.view_proj();
        let ndc = |p: Vec3| vp.project_point3(p);
        assert!(ndc(Vec3::X).x > ndc(Vec3::ZERO).x);
        assert!(ndc(Vec3::Y).y > ndc(Vec3::ZERO).y);
        let z = ndc(Vec3::ZERO).z;
        assert!(
            (0.0..=1.0).contains(&z),
            "depth must be in wgpu 0..1 range, got {z}"
        );
    }

    #[test]
    fn pitch_wraps_so_the_scene_can_turn_upside_down() {
        let mut c = Camera::default();
        c.orbit(0.0, std::f32::consts::PI * 100.0, 0.01);
        assert!(c.pitch.abs() <= std::f32::consts::PI);
        assert!(c.view_proj().to_cols_array().iter().all(|v| v.is_finite()));
        // Half a turn up and over: the eye is on the far side and screen-up points down.
        let mut c = Camera::default();
        c.apply_preset(ViewPreset::Front);
        c.orbit(0.0, 180.0, std::f32::consts::PI / 180.0);
        assert!(c.up().y < -0.99, "upside down: {}", c.up());
        assert!(c.eye().z < 0.0);
        let up = c.up();
        let forward = (c.target - c.eye()).normalize();
        assert!(up.dot(forward).abs() < 1e-4);
    }

    #[test]
    fn zoom_is_exponential_and_clamped() {
        let mut c = Camera {
            distance: 100.0,
            ..Camera::default()
        };
        c.zoom(1.0);
        let one = c.distance;
        c.zoom(1.0);
        assert!(
            ((c.distance / one) - (one / 100.0)).abs() < 1e-4,
            "constant ratio per notch"
        );
        c.zoom(-1.0);
        assert!((c.distance - one).abs() < 1e-3);
        c.zoom(1e6);
        assert_eq!(c.distance, MIN_DISTANCE);
        c.zoom(-1e6);
        assert_eq!(c.distance, MAX_DISTANCE);
    }

    #[test]
    fn pan_moves_target_in_view_plane_only() {
        let mut c = Camera {
            distance: 10.0,
            ..Camera::default()
        };
        c.apply_preset(ViewPreset::Front);
        c.pan(100.0, 0.0, 800.0);
        assert!(
            c.target.x < 0.0,
            "dragging right moves the scene right (target left)"
        );
        assert!(c.target.y.abs() < 1e-5 && c.target.z.abs() < 1e-5);
        let before = c.eye() - c.target;
        c.pan(0.0, 50.0, 800.0);
        assert!(c.target.y > 0.0);
        assert!(
            close(c.eye() - c.target, before),
            "pan must not change orientation/distance"
        );
    }

    #[test]
    fn uniform_is_plain_old_data() {
        assert_eq!(std::mem::size_of::<CameraUniform>(), 80);
        let _ = bytemuck::bytes_of(&Camera::default().uniform());
    }
}
