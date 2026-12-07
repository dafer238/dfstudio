//! Colour button with a picker that copies and pastes colours.
//!
//! egui's own picker copies a colour but has no paste. This one adds a hex
//! field and Copy and Paste buttons. Copy puts `#rrggbb` on the system
//! clipboard and keeps the colour in the app, so Paste works in any other
//! colour button even where the system clipboard cannot be read. Paste reads
//! the system clipboard first, so a colour copied in another program works
//! too, in the forms `#rrggbb`, `rrggbb`, `r, g, b` (0-255) or `r, g, b`
//! (0-1, as egui's copy button writes when it shows floats).

use egui::{Color32, Id, Popup, PopupCloseBehavior, Response, Sense, StrokeKind, Ui};

/// The colour copied last in the app.
fn store_id() -> Id {
    Id::NULL.with("dfstudio_colour_clipboard")
}

/// `#rrggbb`.
pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A colour from text: `#rrggbb`, `rrggbb`, `#rgb`, or three numbers
/// separated by commas, spaces or semicolons, 0-255, or 0-1 when all have a
/// decimal point and none exceeds 1. A fourth number (alpha) is ignored.
pub fn parse(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    let t = t.strip_prefix("0x").unwrap_or(t);
    if t.chars().all(|c| c.is_ascii_hexdigit()) {
        let h = |a: &str| u8::from_str_radix(a, 16).ok();
        return match t.len() {
            6 | 8 => Some([h(&t[0..2])?, h(&t[2..4])?, h(&t[4..6])?]),
            3 => Some([h(&t[0..1])? * 17, h(&t[1..2])? * 17, h(&t[2..3])? * 17]),
            _ => None,
        };
    }
    let inner = s.trim().trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_matches(|c| c == '(' || c == ')' || c == '[' || c == ']');
    let parts: Vec<&str> = inner.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let v: Vec<f64> = parts[..3].iter().map(|p| p.parse::<f64>().ok()).collect::<Option<_>>()?;
    if v.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return None;
    }
    let unit = parts[..3].iter().all(|p| p.contains('.')) && v.iter().all(|x| *x <= 1.0);
    let k = if unit { 255.0 } else { 1.0 };
    if v.iter().any(|x| x * k > 255.0 + 1e-9) {
        return None;
    }
    Some([(v[0] * k).round() as u8, (v[1] * k).round() as u8, (v[2] * k).round() as u8])
}

/// The system clipboard's text, if it can be read here.
fn system_text() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// The colour to paste: the system clipboard's when it holds one, else the
/// one copied last in the app.
fn pasted(ui: &Ui) -> Option<[u8; 3]> {
    system_text().and_then(|s| parse(&s)).or_else(|| ui.data(|d| d.get_temp::<[u8; 3]>(store_id())))
}

/// A colour button that opens the picker; drop-in for
/// `ui.color_edit_button_srgb`. The response is marked changed when the
/// colour changes.
pub fn edit_srgb(ui: &mut Ui, c: &mut [u8; 3]) -> Response {
    let popup_id = ui.auto_id_with("colour_popup");
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    let size = ui.spacing().interact_size;
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let v = if open { &ui.visuals().widgets.open } else { ui.style().interact(&resp) };
        let r = rect.expand(v.expansion);
        ui.painter().rect_filled(r.shrink(1.0), v.corner_radius, Color32::from_rgb(c[0], c[1], c[2]));
        ui.painter().rect_stroke(r, v.corner_radius, (1.0, v.bg_stroke.color), StrokeKind::Inside);
    }
    let before = *c;
    Popup::menu(&resp).id(popup_id).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.spacing_mut().slider_width = 275.0;
        let mut col = Color32::from_rgb(c[0], c[1], c[2]);
        if egui::widgets::color_picker::color_picker_color32(ui, &mut col, egui::color_picker::Alpha::Opaque) {
            *c = [col.r(), col.g(), col.b()];
        }
        ui.horizontal(|ui| {
            // The text being typed lives in memory while the field has focus.
            let tid = ui.scope_id().with("hex");
            let mut text = ui.data(|d| d.get_temp::<String>(tid)).unwrap_or_else(|| hex(*c));
            let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(70.0).font(egui::TextStyle::Monospace)).on_hover_text("Hex #rrggbb or r, g, b");
            if r.has_focus() {
                if let Some(v) = parse(&text) {
                    *c = v;
                }
                ui.data_mut(|d| d.insert_temp(tid, text));
            } else {
                ui.data_mut(|d| d.remove::<String>(tid));
            }
            if ui.button("Copy").on_hover_text("Copy this colour (as #rrggbb) to paste it in another colour").clicked() {
                ui.copy_text(hex(*c));
                ui.data_mut(|d| d.insert_temp(store_id(), *c));
            }
            // The system clipboard is read only on a click, not every frame.
            if ui.button("Paste").on_hover_text("Set the colour on the clipboard (#rrggbb or r, g, b), or the one copied last here").clicked() {
                if let Some(p) = pasted(ui) {
                    *c = p;
                }
            }
        });
    });
    if *c != before {
        resp.mark_changed();
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_colours() {
        assert_eq!(parse("#1f77b4"), Some([0x1f, 0x77, 0xb4]));
        assert_eq!(parse("1F77B4"), Some([0x1f, 0x77, 0xb4]));
        assert_eq!(parse("#fff"), Some([255, 255, 255]));
        assert_eq!(parse("31, 119, 180"), Some([31, 119, 180]));
        assert_eq!(parse("rgb(31, 119, 180)"), Some([31, 119, 180]));
        assert_eq!(parse("1.000, 0.500, 0.000"), Some([255, 128, 0]));
        assert_eq!(parse("1, 0, 0"), Some([1, 0, 0]));
        assert_eq!(parse("300, 0, 0"), None);
        assert_eq!(parse("hello"), None);
    }
}
