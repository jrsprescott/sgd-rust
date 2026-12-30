//! Tamaño de la ventana según el monitor donde está, con la escala que tenga en Windows.

#[cfg(windows)]
#[path = "windows/monitor.rs"]
mod monitor;

#[cfg(windows)]
pub use monitor::{dock, open, refit};

/// Fuera de Windows el sistema ya mantiene la ventana dentro del monitor.
#[cfg(not(windows))]
pub fn open(_window: isize, _at: Option<(i32, i32)>) {}

#[cfg(not(windows))]
pub fn refit(_window: isize) {}

/// Tamaño con que se diseñó la ventana, en puntos: si hay menos sitio, todo se encoge en proporción.
pub const DESIGN: (f32, f32) = (1040.0, 600.0);
/// Más pequeño que esto no se lee.
pub const MIN_ZOOM: f32 = 0.55;

/// Cuánto encoger todo para que quepa en un espacio de `size` puntos.
pub fn zoom(size: (f32, f32)) -> f32 {
    let fit = (size.0 / DESIGN.0).min(size.1 / DESIGN.1).clamp(MIN_ZOOM, 1.0);
    // Por pasos: así no se redibuja todo por cada píxel al cambiar el tamaño.
    (fit * 20.0).floor() / 20.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_to_fit() {
        // 1024x768 al 100 %, 1366x768 al 125 % y 4K al 150 %.
        assert!((zoom((1008.0, 690.0)) - 0.95).abs() < 0.001);
        assert!((zoom((1092.0, 540.0)) - 0.9).abs() < 0.001);
        assert_eq!(zoom((2560.0, 1400.0)), 1.0);
        assert!(zoom((100.0, 100.0)) >= 0.5);
    }
}
