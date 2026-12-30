//! Aspecto de la aplicación: letra, colores y piezas que comparten todas las ventanas.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Layout,
    Margin, Rect, Response, RichText, Role, Sense, Shadow, Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, pos2, vec2,
};

/// Texto principal.
pub const INK: Color32 = Color32::from_rgb(0x1D, 0x1D, 0x1F);
/// Texto secundario.
pub const MUTED: Color32 = Color32::from_rgb(0x6A, 0x6A, 0x70);
/// Acción principal y selección.
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x66, 0xDB);
/// Errores y certificados caducados.
pub const RED: Color32 = Color32::from_rgb(0xC0, 0x15, 0x2B);
pub const GREEN: Color32 = Color32::from_rgb(0x17, 0x74, 0x3F);
pub const AMBER: Color32 = Color32::from_rgb(0x95, 0x4E, 0x00);
/// Barras y ventanas.
pub const CHROME: Color32 = Color32::from_rgb(0xF6, 0xF6, 0xF8);
pub const SIDEBAR: Color32 = Color32::from_rgb(0xEF, 0xEF, 0xF3);
/// Fondo del documento.
pub const DESK: Color32 = Color32::from_rgb(0xDF, 0xE1, 0xE6);
/// Líneas de separación y bordes.
pub const LINE: Color32 = Color32::from_rgb(0xDC, 0xDC, 0xE1);
const BORDER: Color32 = Color32::from_rgb(0xC4, 0xC4, 0xCB);
const TINT: Color32 = Color32::from_rgb(0xE5, 0xF0, 0xFE);

/// Letra de los títulos.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// Letra de los iconos.
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Dibujo de un botón y su color. Los logos de las firmas no están aquí: son imágenes.
fn glyph(name: &str) -> Option<(&'static str, Color32)> {
    let gray = Color32::from_rgb(0x3F, 0x3F, 0x46);
    Some(match name {
        "pdf" => ("\u{e702}", RED),
        "open" => ("\u{e256}", Color32::from_rgb(0xB0, 0x6A, 0x00)),
        "printing" => ("\u{e3dc}", gray),
        "find" => ("\u{e30c}", gray),
        "help" => ("\u{e3e8}", ACCENT),
        "verificar2" => ("\u{e606}", GREEN),
        "start" => ("\u{e132}", gray),
        "fback" => ("\u{e128}", gray),
        "back" => ("\u{e138}", gray),
        "forward" => ("\u{e13a}", gray),
        "fforward" => ("\u{e12a}", gray),
        "end" => ("\u{e130}", gray),
        _ => return None,
    })
}

/// Botón con icono de la barra; `None` si ese nombre no tiene dibujo.
pub fn icon_button(ui: &mut Ui, name: &str, tip: &str, side: f32) -> Option<Response> {
    let (text, color) = glyph(name)?;
    let (rect, response) = ui.allocate_exact_size(vec2(side + 14.0, side + 10.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), tip));
    if response.hovered() || response.has_focus() {
        let fill = if response.is_pointer_button_down_on() { 26 } else { 14 };
        ui.painter().rect_filled(rect, 8.0, Color32::from_black_alpha(fill));
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, icons(side), color);
    Some(response)
}

/// Color del grupo al que pertenece una opción de menú.
const VIOLET: Color32 = Color32::from_rgb(0x7C, 0x3A, 0xED);

/// Dibujo de una opción de menú y su color.
fn menu_glyph(name: &str) -> (&'static str, Color32) {
    let gray = Color32::from_rgb(0x52, 0x52, 0x5B);
    match name {
        "save" => ("\u{e248}", ACCENT),
        "close" => ("\u{e4f8}", gray),
        "quit" => ("\u{e42a}", RED),
        "goto" => ("\u{e1c8}", ACCENT),
        "number" => ("\u{e2a2}", gray),
        "page" => ("\u{e626}", ACCENT),
        "height" => ("\u{eb04}", ACCENT),
        "width" => ("\u{eb06}", ACCENT),
        "full" => ("\u{e0a2}", ACCENT),
        "001" => ("\u{ebac}", ACCENT),
        "002" => ("\u{e756}", VIOLET),
        "003" => ("\u{e184}", GREEN),
        "005" => ("\u{e010}", AMBER),
        "006" => ("\u{e5e8}", RED),
        "settings" => ("\u{e3ac}", ACCENT),
        "chosen" => ("\u{eb08}", ACCENT),
        "other" => ("\u{e18a}", MUTED),
        "certificates" => ("\u{e766}", ACCENT),
        "card" => ("\u{e2c8}", GREEN),
        "clean" => ("\u{e4a6}", RED),
        "languages" => ("\u{e4a2}", GREEN),
        // Las firmas que añade el usuario llevan un sello.
        _ => glyph(name).unwrap_or(("\u{ea48}", VIOLET)),
    }
}

/// Prepara el aspecto de un menú desplegado.
pub fn menu(ui: &mut Ui) {
    ui.set_min_width(210.0);
    ui.spacing_mut().button_padding = vec2(10.0, 6.0);
    ui.spacing_mut().interact_size.y = 32.0;
    ui.spacing_mut().icon_spacing = 10.0;
    ui.spacing_mut().item_spacing.y = 2.0;
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        state.weak_bg_fill = TINT;
        state.bg_fill = TINT;
        state.bg_stroke = Stroke::NONE;
        state.corner_radius = CornerRadius::same(7);
    }
}

/// Icono y texto de una opción de menú.
pub fn menu_label(icon: &str, text: &str) -> (RichText, RichText) {
    let (glyph, color) = menu_glyph(icon);
    (RichText::new(glyph).font(icons(18.0)).color(color), RichText::new(text).color(INK))
}

/// Dos botones flotantes. Devuelve `true` si se pulsó el principal y `false` si se pulsó el otro.
pub fn choice(ui: &mut Ui, accept: &str, cancel: &str) -> Option<bool> {
    let shadow = egui::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(50) };
    let frame = Frame::new().fill(Color32::WHITE).stroke(Stroke::new(1.0, BORDER)).corner_radius(11).shadow(shadow);
    let label = |icon: &str, text: &str, color: Color32| {
        let icon = RichText::new(icon).font(icons(16.0)).color(color);
        (icon, RichText::new(text).font(semibold(13.0)).color(color))
    };
    frame
        .inner_margin(6)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let size = vec2(0.0, 32.0);
                let main = Button::new(label("\u{e182}", accept, Color32::WHITE));
                let main = main.fill(ACCENT).stroke(Stroke::NONE).min_size(size);
                let accepted = ui.add(main.wrap_mode(egui::TextWrapMode::Extend)).clicked();
                let other = Button::new(label("\u{e4f6}", cancel, INK)).min_size(size);
                let canceled = ui.add(other.wrap_mode(egui::TextWrapMode::Extend)).clicked();
                if accepted { Some(true) } else { canceled.then_some(false) }
            })
            .inner
        })
        .inner
}

/// Pantalla de inicio. Devuelve el botón que se pulsó.
pub fn welcome(ui: &mut Ui) -> Option<&'static str> {
    const FILES: &str = "Abrir PDF";
    const FOLDER: &str = "Abrir carpeta";
    let is_over = ui.input(|i| !i.raw.hovered_files.is_empty());
    let space = ui.available_rect_before_wrap();
    let size = vec2(460.0, 290.0).min(space.size() - vec2(24.0, 24.0));
    let rect = Rect::from_center_size(space.center(), size);
    let (fill, line) = if is_over { (TINT, ACCENT) } else { (Color32::from_rgb(0xF8, 0xF8, 0xFA), BORDER) };
    let painter = ui.painter();
    painter.rect_filled(rect, 18.0, fill);
    // Borde a rayas que sigue las esquinas redondeadas.
    let mut path = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(&mut path, egui::epaint::RoundedRect::new(rect, 18.0));
    path.extend(path.first().copied());
    painter.extend(egui::Shape::dashed_line(&path, Stroke::new(1.5, line), 7.0, 5.0));
    let mut pressed = None;
    let inside = rect.shrink2(vec2(24.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(inside).layout(Layout::top_down(Align::Center)), |ui| {
        ui.add_space(((size.y - 172.0) / 2.0).max(4.0));
        ui.label(RichText::new("\u{e232}").font(icons(58.0)).color(ACCENT));
        ui.add_space(6.0);
        ui.label(RichText::new("Arrastre aquí sus documentos PDF, o una carpeta").font(semibold(15.5)));
        muted(ui, "También puede elegirlos con estos botones");
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            const WIDE: f32 = 130.0;
            ui.add_space(((ui.available_width() - WIDE * 2.0 - 8.0) / 2.0).max(0.0));
            let text = RichText::new(FILES).font(semibold(13.0)).color(Color32::WHITE);
            let main = Button::new(text).fill(ACCENT).stroke(Stroke::NONE).min_size(vec2(WIDE, 34.0));
            if ui.add(main).clicked() {
                pressed = Some(FILES);
            }
            if ui.add(Button::new(FOLDER).min_size(vec2(WIDE, 34.0))).clicked() {
                pressed = Some(FOLDER);
            }
        });
    });
    pressed
}

/// Letra del sello de la firma, con las mismas medidas que la que lleva el PDF.
pub fn stamp_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("stamp".into()))
}

fn fonts() -> FontDefinitions {
    let folder = if cfg!(windows) {
        std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from).join("Fonts")
    } else {
        PathBuf::from("/System/Library/Fonts/Supplemental")
    };
    let mut fonts = FontDefinitions::default();
    let regular = include_bytes!("../recursos/fuentes/Inter-Regular.ttf");
    let semibold = include_bytes!("../recursos/fuentes/Inter-SemiBold.ttf");
    fonts.font_data.insert("inter".into(), Arc::new(FontData::from_static(regular)));
    fonts.font_data.insert("inter-semibold".into(), Arc::new(FontData::from_static(semibold)));
    let mut spare = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // Para nombres y símbolos que no estén en Inter.
    for (name, file) in [("segoe", "segoeui.ttf"), ("symbols", "seguisym.ttf"), ("mac", "Arial Unicode.ttf")] {
        if let Ok(data) = std::fs::read(folder.join(file)) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            spare.push(name.into());
        }
    }
    let with = |first: &str| std::iter::once(first.to_owned()).chain(spare.iter().cloned()).collect::<Vec<_>>();
    let mut stamp = with("inter");
    if let Ok(data) = std::fs::read(folder.join(if cfg!(windows) { "arial.ttf" } else { "Arial.ttf" })) {
        fonts.font_data.insert("arial".into(), Arc::new(FontData::from_owned(data)));
        stamp.insert(0, "arial".into());
    }
    let icons = include_bytes!("../recursos/fuentes/Phosphor.ttf");
    fonts.font_data.insert("phosphor".into(), Arc::new(FontData::from_static(icons)));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["phosphor".into()]);
    fonts.families.insert(FontFamily::Name("stamp".into()), stamp);
    fonts.families.insert(FontFamily::Name("semibold".into()), with("inter-semibold"));
    fonts.families.insert(FontFamily::Proportional, with("inter"));
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Light);
    ctx.global_style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        s.spacing.button_padding = vec2(11.0, 5.0);
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = Margin::same(6);
        let v = &mut s.visuals;
        v.override_text_color = Some(INK);
        v.panel_fill = CHROME;
        v.window_fill = CHROME;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(9);
        v.window_shadow = Shadow { offset: [0, 14], blur: 44, spread: 0, color: Color32::from_black_alpha(70) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(45) };
        v.text_edit_bg_color = Some(Color32::WHITE);
        v.selection.bg_fill = Color32::from_rgb(0xCF, 0xE3, 0xFD);
        v.selection.stroke = Stroke::new(1.5, ACCENT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        let widgets = &mut v.widgets;
        let looks = [
            (&mut widgets.inactive, Color32::WHITE, BORDER),
            (&mut widgets.hovered, Color32::from_rgb(0xEC, 0xEC, 0xF1), BORDER),
            (&mut widgets.active, Color32::from_rgb(0xDE, 0xDE, 0xE5), BORDER),
            (&mut widgets.open, Color32::from_rgb(0xE6, 0xE6, 0xEC), BORDER),
        ];
        for (w, fill, border) in looks {
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke) = (fill, fill, Stroke::new(1.0, border));
            (w.corner_radius, w.expansion) = (CornerRadius::same(7), 0.0);
        }
    });
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Marco de las barras y del panel lateral.
pub fn bar(fill: Color32) -> Frame {
    Frame::new().fill(fill).inner_margin(Margin::symmetric(10, 5))
}

/// Marco de la cabecera, donde está el menú principal.
pub fn header() -> Frame {
    Frame::new().fill(Color32::WHITE).inner_margin(Margin::symmetric(16, 7))
}

/// Marco de la barra de botones, alineada con la cabecera.
pub fn tools() -> Frame {
    Frame::new().fill(CHROME).inner_margin(Margin::symmetric(12, 6))
}

/// Logo y nombre del programa, al principio de la cabecera.
pub fn brand(ui: &mut Ui, logo: Option<&egui::TextureHandle>) {
    if let Some(logo) = logo {
        ui.add(egui::Image::new(logo).fit_to_exact_size(vec2(26.0, 26.0)));
    }
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(crate::ui::TITLE).font(semibold(15.0)).color(INK)).extend());
    ui.add_space(10.0);
    let (line, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(line, 0.0, LINE);
    ui.add_space(10.0);
}

/// Aspecto de los botones del menú principal: redondeados, y azules mientras están abiertos.
pub fn menu_bar(style: &mut egui::Style) {
    style.spacing.button_padding = vec2(13.0, 6.0);
    style.spacing.item_spacing.x = 4.0;
    style.spacing.interact_size.y = 32.0;
    style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
    let widgets = &mut style.visuals.widgets;
    widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    widgets.hovered.weak_bg_fill = Color32::from_black_alpha(14);
    for state in [&mut widgets.active, &mut widgets.open] {
        state.weak_bg_fill = TINT;
        state.fg_stroke.color = ACCENT;
    }
    for state in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        state.bg_stroke = Stroke::NONE;
        state.corner_radius = CornerRadius::same(9);
    }
}

/// Un menú de la cabecera, en azul mientras está abierto.
pub fn main_menu(ui: &mut Ui, text: &str, content: impl FnOnce(&mut Ui)) {
    let id = egui::Id::unique(("menú principal", text));
    let was_open = ui.data(|d| d.get_temp(id).unwrap_or(false));
    let button = if was_open { Button::new(RichText::new(text).color(ACCENT)).fill(TINT) } else { Button::new(text) };
    let (_, inner) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        menu(ui);
        content(ui);
    });
    // Solo se sabe si está abierto después de dibujarlo: el color cambia en el cuadro siguiente.
    let is_open = inner.is_some();
    if is_open != was_open {
        ui.data_mut(|d| d.insert_temp(id, is_open));
        ui.ctx().request_repaint();
    }
}

/// Marco de las ventanas.
pub fn window(ctx: &egui::Context) -> Frame {
    Frame::window(&ctx.global_style()).inner_margin(20)
}

/// Título de una ventana y, si lo hay, un detalle debajo.
pub fn heading(ui: &mut Ui, text: &str, detail: &str) {
    ui.label(RichText::new(text).font(semibold(18.0)));
    if !detail.is_empty() {
        ui.label(RichText::new(detail).color(MUTED));
    }
    ui.add_space(8.0);
}

pub fn strong(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).font(semibold(13.0)))
}

/// Título de un grupo.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).font(semibold(11.5)).color(MUTED));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).color(MUTED))
}

/// Recuadro blanco que agrupa datos.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::new().fill(Color32::WHITE).stroke(Stroke::new(1.0, LINE)).corner_radius(10).inner_margin(12);
    let show = |ui: &mut Ui| {
        ui.set_width(ui.available_width());
        add(ui)
    };
    frame.show(ui, show).inner
}

/// Estado de algo, que decide su color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warning,
    Bad,
}

impl Tone {
    pub fn ink(self) -> Color32 {
        match self {
            Self::Good => GREEN,
            Self::Warning => AMBER,
            Self::Bad => RED,
        }
    }

    fn back(self) -> Color32 {
        match self {
            Self::Good => Color32::from_rgb(0xDF, 0xF5, 0xE6),
            Self::Warning => Color32::from_rgb(0xFF, 0xEF, 0xD6),
            Self::Bad => Color32::from_rgb(0xFD, 0xE4, 0xE7),
        }
    }
}

/// Aviso en un recuadro de color.
pub fn notice(ui: &mut Ui, tone: Tone, text: &str) {
    ui.add_space(4.0);
    Frame::new().fill(tone.back()).corner_radius(8).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(tone.ink()));
    });
}

/// Fila de una lista en la que se elige.
pub struct Row<'a> {
    pub title: &'a str,
    pub lines: &'a [String],
    /// Etiqueta de estado, a la derecha.
    pub state: Option<(&'a str, Tone)>,
    /// Texto bajo la etiqueta.
    pub note: &'a str,
    pub is_chosen: bool,
    pub is_usable: bool,
}

impl Row<'_> {
    pub fn show(&self, ui: &mut Ui) -> Response {
        const EDGE: f32 = 12.0;
        const LINE_HEIGHT: f32 = 18.0;
        let height = 2.0 * 10.0 + 18.0 + self.lines.len() as f32 * LINE_HEIGHT;
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, self.is_usable, self.is_chosen, self.title));
        let fill = match (self.is_chosen, self.is_usable) {
            (true, _) => TINT,
            (false, false) => Color32::from_rgb(0xFA, 0xFA, 0xFB),
            (false, true) if response.hovered() => Color32::from_rgb(0xF5, 0xF8, 0xFD),
            (false, true) => Color32::WHITE,
        };
        let stroke =
            if self.is_chosen || response.has_focus() { Stroke::new(1.5, ACCENT) } else { Stroke::new(1.0, LINE) };
        let painter = ui.painter_at(rect);
        painter.rect(rect, 9.0, fill, stroke, StrokeKind::Inside);
        // Botón redondo de selección; lo que no se puede elegir no lo lleva.
        let center = pos2(rect.left() + EDGE + 8.0, rect.center().y);
        if self.is_chosen {
            painter.circle_filled(center, 8.0, ACCENT);
            painter.circle_filled(center, 3.2, Color32::WHITE);
        } else if self.is_usable {
            painter.circle(center, 7.5, Color32::WHITE, Stroke::new(1.0, BORDER));
        } else {
            painter.line_segment([center - vec2(5.0, 0.0), center + vec2(5.0, 0.0)], Stroke::new(1.5, BORDER));
        }
        let mut right = rect.right() - EDGE;
        let top = rect.top() + 10.0;
        if let Some((text, tone)) = self.state {
            let galley = painter.layout_no_wrap(text.to_owned(), semibold(11.5), tone.ink());
            let size = galley.size() + vec2(16.0, 6.0);
            let pill = Rect::from_min_size(pos2(right - size.x, top - 1.0), size);
            painter.rect_filled(pill, size.y / 2.0, tone.back());
            painter.galley(pill.min + vec2(8.0, 3.0), galley, tone.ink());
            let mut wide = size.x;
            if !self.note.is_empty() {
                let at = pos2(right, top + 27.0);
                let note = painter.text(at, Align2::RIGHT_TOP, self.note, FontId::proportional(11.5), tone.ink());
                wide = wide.max(note.width());
            }
            right -= wide + 12.0;
        }
        let left = center.x + 20.0;
        let line = |text: &str, font: FontId, color: Color32, y: f32| {
            let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
            job.wrap = TextWrapping::truncate_at_width(right - left);
            painter.galley(pos2(left, y), painter.layout_job(job), color);
        };
        line(self.title, semibold(13.0), if self.is_usable { INK } else { MUTED }, top);
        for (i, text) in self.lines.iter().enumerate() {
            line(text, FontId::proportional(12.0), MUTED, top + 20.0 + i as f32 * LINE_HEIGHT);
        }
        response.on_hover_text(self.title)
    }
}

/// Casilla azul con su marca blanca.
pub fn checkbox(ui: &mut Ui, value: &mut bool, text: &str) -> Response {
    const SIDE: f32 = 16.0;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(13.0), INK);
    let gap = if text.is_empty() { 0.0 } else { 7.0 };
    let size = vec2(SIDE + gap + galley.size().x, galley.size().y.max(SIDE + 2.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, text));
    let square = Rect::from_center_size(pos2(rect.left() + SIDE / 2.0, rect.center().y), vec2(SIDE, SIDE));
    let painter = ui.painter();
    let ring = if response.has_focus() || response.hovered() { ACCENT } else { BORDER };
    if *value {
        painter.rect_filled(square, 4.5, ACCENT);
        let at = |x: f32, y: f32| square.min + vec2(x, y) * SIDE;
        painter.line(vec![at(0.25, 0.53), at(0.43, 0.70), at(0.76, 0.32)], Stroke::new(1.8, Color32::WHITE));
    } else {
        painter.rect(square, 4.5, Color32::WHITE, Stroke::new(1.0, ring), StrokeKind::Inside);
    }
    painter.galley(pos2(square.right() + gap, rect.center().y - galley.size().y / 2.0), galley, INK);
    response
}

/// Pestañas. Devuelve la que se pulsó, si no era la abierta.
pub fn tabs<T: Copy + PartialEq>(ui: &mut Ui, open: T, all: &[(T, &str)]) -> Option<T> {
    let mut pressed = None;
    ui.horizontal(|ui| {
        for &(value, text) in all {
            let is_open = value == open;
            let color = if is_open { ACCENT } else { INK };
            let button = Button::new(RichText::new(text).font(semibold(13.0)).color(color)).min_size(vec2(130.0, 32.0));
            let button = if is_open { button.fill(TINT).stroke(Stroke::new(1.0, ACCENT)) } else { button };
            if ui.add(button).clicked() && !is_open {
                pressed = Some(value);
            }
        }
    });
    pressed
}

/// Botón de la parte baja de una ventana.
#[derive(Debug, Clone, Copy)]
pub struct Action<'a> {
    pub text: &'a str,
    pub is_enabled: bool,
    /// Por qué no se puede usar.
    pub why: &'a str,
    /// Si borra algo: va en rojo.
    pub is_danger: bool,
}

impl<'a> Action<'a> {
    pub const fn new(text: &'a str) -> Self {
        Self { text, is_enabled: true, why: "", is_danger: false }
    }
}

/// Botones de una ventana: la acción principal, en azul, al final a la derecha. Devuelve el que se pulsó.
pub fn footer<'a>(
    ui: &mut Ui,
    left: &[Action<'a>],
    cancel: &[Action<'a>],
    main: Option<Action<'a>>,
) -> Option<&'a str> {
    let mut pressed = None;
    let mut add = |ui: &mut Ui, action: &Action<'a>, is_main: bool| {
        let button = if is_main && action.is_enabled {
            let text = RichText::new(action.text).font(semibold(13.0)).color(Color32::WHITE);
            Button::new(text).fill(if action.is_danger { RED } else { ACCENT }).stroke(Stroke::NONE)
        } else {
            Button::new(action.text)
        };
        let response = ui.add_enabled(action.is_enabled, button.min_size(vec2(86.0, 30.0)));
        if response.on_disabled_hover_text(action.why).clicked() {
            pressed = Some(action.text);
        }
    };
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        left.iter().for_each(|a| add(ui, a, false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            main.iter().for_each(|a| add(ui, a, true));
            cancel.iter().for_each(|a| add(ui, a, false));
        });
    });
    pressed
}
