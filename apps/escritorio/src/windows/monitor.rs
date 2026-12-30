//! Coloca la ventana en el monitor donde está el ratón, sin salirse de su zona útil.

use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};

/// Zona útil de un monitor, sin la barra de tareas.
fn work_area(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: estructura local con su tamaño declarado.
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info.rcWork)
}

/// Sitio para una ventana de `width` por `height` dentro de `area`, centrada y sin salirse.
fn centered(area: &RECT, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let (w, h) = (width.min(area.right - area.left), height.min(area.bottom - area.top));
    (area.left + (area.right - area.left - w) / 2, area.top + (area.bottom - area.top - h) / 2, w, h)
}

fn place(window: isize, area: &RECT, width: i32, height: i32) {
    let (x, y, w, h) = centered(area, width, height);
    // SAFETY: ventana propia y abierta.
    unsafe { SetWindowPos(window as _, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Coloca la ventana en el monitor donde está el ratón, ocupando casi toda su zona útil.
///
/// `at` fuerza el monitor que contiene ese punto.
pub fn open(window: isize, at: Option<(i32, i32)>) {
    let mut point = POINT::default();
    // SAFETY: estructura local; si falla, queda el origen, que está en el monitor principal.
    unsafe { GetCursorPos(&mut point) };
    if let Some((x, y)) = at {
        point = POINT { x, y };
    }
    // SAFETY: sin punteros; siempre devuelve el monitor más cercano.
    let Some(area) = work_area(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }) else { return };
    // Dos veces: al entrar en un monitor con otra escala, Windows cambia el tamaño.
    for _ in 0..2 {
        // SAFETY: ventana propia y abierta.
        let dpi = unsafe { GetDpiForWindow(window as _) }.max(96) as i32;
        let (w, h) = ((area.right - area.left) * 9 / 10, (area.bottom - area.top) * 9 / 10);
        place(window, &area, w.min(1500 * dpi / 96), h.min(1000 * dpi / 96));
    }
}

/// Pone la ventana abajo a la derecha, junto al reloj, con ese tamaño en puntos.
pub fn dock(window: isize, width: f32, height: f32) {
    /// Separación de los bordes, en puntos.
    const GAP: f32 = 12.0;
    // La barra con el reloj está en el monitor principal, que contiene el origen.
    // SAFETY: sin punteros; siempre devuelve el monitor más cercano.
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST) };
    let Some(area) = work_area(monitor) else { return };
    for _ in 0..2 {
        // SAFETY: ventana propia y abierta.
        let scale = unsafe { GetDpiForWindow(window as _) }.max(96) as f32 / 96.0;
        let (x, y, w, h) = corner(&area, (width * scale) as i32, (height * scale) as i32, (GAP * scale) as i32);
        // SAFETY: ventana propia y abierta.
        unsafe { SetWindowPos(window as _, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

/// Sitio en la esquina inferior derecha de `area`, sin salirse.
fn corner(area: &RECT, width: i32, height: i32, gap: i32) -> (i32, i32, i32, i32) {
    let (w, h) = (width.min(area.right - area.left - 2 * gap), height.min(area.bottom - area.top - 2 * gap));
    (area.right - gap - w, area.bottom - gap - h, w, h)
}

/// Si la ventana quedó más grande que su monitor, o con los botones fuera, la vuelve a meter.
pub fn refit(window: isize) {
    let mut rect = RECT::default();
    // SAFETY: ventana propia y estructura local.
    let is_fixed = unsafe {
        IsIconic(window as _) != 0 || IsZoomed(window as _) != 0 || GetWindowRect(window as _, &mut rect) == 0
    };
    if is_fixed {
        return;
    }
    // SAFETY: ventana propia.
    let Some(area) = work_area(unsafe { MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST) }) else { return };
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w > area.right - area.left || h > area.bottom - area.top {
        place(window, &area, w, h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_any_monitor() {
        // Monitor a la izquierda del principal y más pequeño que la ventana.
        let area = RECT { left: -1366, top: 0, right: 0, bottom: 728 };
        assert_eq!(centered(&area, 5000, 5000), (-1366, 0, 1366, 728));
        assert_eq!(centered(&area, 1000, 600), (-1183, 64, 1000, 600));
        assert_eq!(corner(&area, 380, 600, 12), (-392, 116, 380, 600));
        assert_eq!(corner(&area, 380, 5000, 12), (-392, 12, 380, 704));
    }
}
