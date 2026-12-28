use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Canvas, Crop, Fit, Scene, SourceKind, Transform};

/// Colocaciones con nombre, para no obligar a nadie a calcular píxeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Todo el lienzo.
    Full,
    /// Recuadro pequeño en una esquina, con margen.
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// Recuadro centrado al 60 %.
    Center,
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    /// Banda inferior para rótulos.
    LowerThird,
}

impl Placement {
    pub const ALL: [Self; 11] = [
        Self::Full,
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::Center,
        Self::LeftHalf,
        Self::RightHalf,
        Self::TopHalf,
        Self::BottomHalf,
        Self::LowerThird,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Pantalla completa",
            Self::TopLeft => "Arriba a la izquierda",
            Self::TopRight => "Arriba a la derecha",
            Self::BottomLeft => "Abajo a la izquierda",
            Self::BottomRight => "Abajo a la derecha",
            Self::Center => "Centro",
            Self::LeftHalf => "Mitad izquierda",
            Self::RightHalf => "Mitad derecha",
            Self::TopHalf => "Mitad superior",
            Self::BottomHalf => "Mitad inferior",
            Self::LowerThird => "Rótulo inferior",
        }
    }

    pub(crate) fn rect(self, canvas: Canvas) -> (f32, f32, f32, f32) {
        let (cw, ch) = (canvas.width as f32, canvas.height as f32);
        let margin = (cw.min(ch) * 0.03).round();
        // Recuadro de esquina 16:9, relativo al ancho; en vertical necesita más.
        let w = (cw * if canvas.is_vertical() { 0.45 } else { 0.25 }).round();
        let h = (w * 9.0 / 16.0).round();
        let (right, bottom) = (cw - w - margin, ch - h - margin);
        match self {
            Self::Full => (0.0, 0.0, cw, ch),
            Self::TopLeft => (margin, margin, w, h),
            Self::TopRight => (right, margin, w, h),
            Self::BottomLeft => (margin, bottom, w, h),
            Self::BottomRight => (right, bottom, w, h),
            Self::Center => ((cw * 0.2).round(), (ch * 0.2).round(), (cw * 0.6).round(), (ch * 0.6).round()),
            Self::LeftHalf => (0.0, 0.0, cw / 2.0, ch),
            Self::RightHalf => (cw / 2.0, 0.0, cw / 2.0, ch),
            Self::TopHalf => (0.0, 0.0, cw, ch / 2.0),
            Self::BottomHalf => (0.0, ch / 2.0, cw, ch / 2.0),
            Self::LowerThird => (margin, (ch * 0.78).round(), cw - 2.0 * margin, (ch * 0.17).round()),
        }
    }
}

/// Reparte una escena en un lienzo con otra forma.
///
/// Si la orientación cambia, la captura principal pasa a la mitad superior y la
/// primera cámara llena la inferior: es el reparto habitual de los directos
/// verticales y un punto de partida editable, no una copia deformada. Lo demás
/// conserva su posición relativa.
pub fn adapt_to_canvas(scene: &mut Scene, canvas: Canvas) {
    let from = std::mem::replace(&mut scene.canvas, canvas);
    if from == canvas {
        return;
    }
    let (sx, sy) = (canvas.width as f32 / from.width as f32, canvas.height as f32 / from.height as f32);
    let to_vertical = canvas.is_vertical() && !from.is_vertical();
    let is_screen = |k: &SourceKind| matches!(k, SourceKind::Display { .. } | SourceKind::Window { .. });
    let screen = scene.sources.iter().position(|s| s.visible && is_screen(&s.kind));
    let camera = scene.sources.iter().position(|s| s.visible && matches!(s.kind, SourceKind::Camera { .. }));

    for (i, source) in scene.sources.iter_mut().enumerate() {
        let t = &mut source.transform;
        let split = to_vertical && screen.is_some() && camera.is_some();
        if split && (Some(i) == screen || Some(i) == camera) {
            let half = if Some(i) == screen { Placement::TopHalf } else { Placement::BottomHalf };
            let fit = if Some(i) == screen { Fit::Contain } else { Fit::Cover };
            *t = Transform { crop: Crop::default(), fit, ..Transform::placed(half, canvas) };
            continue;
        }
        let covers =
            t.x <= 0.0 && t.y <= 0.0 && t.x + t.width >= from.width as f32 && t.y + t.height >= from.height as f32;
        if covers {
            let (x, y, width, height) = Placement::Full.rect(canvas);
            *t = Transform { x, y, width, height, ..*t };
            continue;
        }
        // Mantiene el centro relativo y la proporción del recuadro.
        let scale = sx.max(sy).min(canvas.width as f32 / t.width).min(canvas.height as f32 / t.height);
        let (cx, cy) = ((t.x + t.width / 2.0) * sx, (t.y + t.height / 2.0) * sy);
        let (w, h) = ((t.width * scale).round(), (t.height * scale).round());
        t.width = w;
        t.height = h;
        t.x = (cx - w / 2.0).clamp(0.0, (canvas.width as f32 - w).max(0.0)).round();
        t.y = (cy - h / 2.0).clamp(0.0, (canvas.height as f32 - h).max(0.0)).round();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Source;

    fn camera() -> SourceKind {
        SourceKind::Camera { device: "cam".into() }
    }

    #[test]
    fn placements_stay_inside_the_canvas() {
        for canvas in [Canvas::HORIZONTAL, Canvas::VERTICAL] {
            for p in Placement::ALL {
                let (x, y, w, h) = p.rect(canvas);
                assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0, "{p:?}");
                assert!(x + w <= canvas.width as f32 + 0.5, "{p:?} {canvas:?}");
                assert!(y + h <= canvas.height as f32 + 0.5, "{p:?} {canvas:?}");
            }
        }
    }

    #[test]
    fn vertical_version_stacks_screen_and_camera() {
        let mut scene = Scene::new("Programar", Canvas::HORIZONTAL);
        let full = Transform::placed(Placement::Full, scene.canvas);
        let corner = Transform::placed(Placement::BottomRight, scene.canvas);
        scene.sources.push(Source::new("Pantalla", SourceKind::Display { device: "d".into() }, full));
        scene.sources.push(Source::new("Cámara", camera(), corner));
        adapt_to_canvas(&mut scene, Canvas::VERTICAL);
        let (screen, cam) = (&scene.sources[0].transform, &scene.sources[1].transform);
        assert_eq!((screen.y, screen.height), (0.0, 960.0));
        assert_eq!((cam.y, cam.height, cam.fit), (960.0, 960.0, Fit::Cover));
    }

    #[test]
    fn other_sources_keep_proportions_and_stay_inside() {
        let mut scene = Scene::new("Rótulo", Canvas::HORIZONTAL);
        let t = Transform::placed(Placement::BottomRight, scene.canvas);
        let ratio = t.width / t.height;
        scene.sources.push(Source::new("Cámara", camera(), t));
        adapt_to_canvas(&mut scene, Canvas::VERTICAL);
        let t = scene.sources[0].transform;
        assert!((t.width / t.height - ratio).abs() < 0.01);
        assert!(t.x >= 0.0 && t.x + t.width <= 1080.0 && t.y + t.height <= 1920.0);
    }
}
