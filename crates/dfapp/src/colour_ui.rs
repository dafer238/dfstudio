//! Colour button with a picker that copies and pastes colours, with an
//! optional opacity.
//!
//! egui's own picker copies a colour but has no paste. This one adds a hex
//! field and Copy and Paste buttons. Copy puts `#rrggbb` (`#rrggbbaa` when
//! translucent) on the system clipboard and keeps the colour in the app, so
//! Paste works in any other colour button even where the system clipboard
//! cannot be read. Paste reads the system clipboard first, so a colour
//! copied in another program works too, in the forms `#rrggbb`,
//! `#rrggbbaa`, `r, g, b[, a]` (0-255) or `r, g, b[, a]` (0-1, as egui's
//! copy button writes when it shows floats).

use egui::ecolor::Hsva;
use egui::widgets::color_picker::{color_picker_hsva_2d, Alpha};
use egui::{Color32, Id, Popup, PopupCloseBehavior, Response, Sense, StrokeKind, Ui};

/// Serde default of an opacity: opaque.
pub fn opaque() -> f32 {
    1.0
}

/// The colour copied last in the app, with its opacity.
fn store_id() -> Id {
    Id::NULL.with("dfstudio_colour_clipboard")
}

/// `#rrggbb`, or `#rrggbbaa` when `a` < 1.
pub fn hex(c: [u8; 3], a: f32) -> String {
    let h = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if a < 1.0 {
        format!("{h}{:02x}", (a.clamp(0.0, 1.0) * 255.0).round() as u8)
    } else {
        h
    }
}

/// A colour and maybe an opacity from text: `#rrggbb`, `#rrggbbaa`, `#rgb`,
/// or three or four numbers separated by commas, spaces or semicolons,
/// 0-255, or 0-1 when all have a decimal point and none exceeds 1.
pub fn parse(s: &str) -> Option<([u8; 3], Option<f32>)> {
    let t = s.trim().trim_start_matches('#');
    let t = t.strip_prefix("0x").unwrap_or(t);
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit()) {
        let h = |a: &str| u8::from_str_radix(a, 16).ok();
        return match t.len() {
            6 => Some(([h(&t[0..2])?, h(&t[2..4])?, h(&t[4..6])?], None)),
            8 => Some(([h(&t[0..2])?, h(&t[2..4])?, h(&t[4..6])?], Some(h(&t[6..8])? as f32 / 255.0))),
            3 => Some(([h(&t[0..1])? * 17, h(&t[1..2])? * 17, h(&t[2..3])? * 17], None)),
            _ => None,
        };
    }
    let inner = s.trim().trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_matches(|c| c == '(' || c == ')' || c == '[' || c == ']');
    let parts: Vec<&str> = inner.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let v: Vec<f64> = parts.iter().map(|p| p.parse::<f64>().ok()).collect::<Option<_>>()?;
    if v.iter().any(|x| !x.is_finite() || *x < 0.0) {
        return None;
    }
    let unit = parts[..3].iter().all(|p| p.contains('.')) && v[..3].iter().all(|x| *x <= 1.0);
    let k = if unit { 255.0 } else { 1.0 };
    if v[..3].iter().any(|x| x * k > 255.0 + 1e-9) {
        return None;
    }
    let rgb = [(v[0] * k).round() as u8, (v[1] * k).round() as u8, (v[2] * k).round() as u8];
    // alpha: 0-1 when it has a decimal point or the colour is 0-1, else 0-255
    let a = v.get(3).map(|a| if unit || parts[3].contains('.') { *a } else { a / 255.0 }).filter(|a| *a <= 1.0 + 1e-9).map(|a| a as f32);
    if parts.len() == 4 && a.is_none() {
        return None;
    }
    Some((rgb, a))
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
fn pasted(ui: &Ui) -> Option<([u8; 3], Option<f32>)> {
    system_text().and_then(|s| parse(&s)).or_else(|| ui.data(|d| d.get_temp::<([u8; 3], Option<f32>)>(store_id())))
}

/// A colour button that opens the picker; drop-in for
/// `ui.color_edit_button_srgb`. The response is marked changed when the
/// colour changes.
pub fn edit_srgb(ui: &mut Ui, c: &mut [u8; 3]) -> Response {
    edit(ui, c, None)
}

/// A colour button whose picker also sets the opacity `a` (0 to 1).
pub fn edit_srgba(ui: &mut Ui, c: &mut [u8; 3], a: &mut f32) -> Response {
    edit(ui, c, Some(a))
}

fn edit(ui: &mut Ui, c: &mut [u8; 3], mut a: Option<&mut f32>) -> Response {
    let popup_id = ui.auto_id_with("colour_popup");
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    let size = ui.spacing().interact_size;
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    let alpha0 = a.as_deref().copied().unwrap_or(1.0).clamp(0.0, 1.0);
    if ui.is_rect_visible(rect) {
        let v = if open { &ui.visuals().widgets.open } else { ui.style().interact(&resp) };
        let r = rect.expand(v.expansion).shrink(1.0);
        let rgb = Color32::from_rgb(c[0], c[1], c[2]);
        if alpha0 < 1.0 {
            // left half: the colour over a checkerboard, to show the opacity
            let half = egui::Rect::from_min_max(r.min, egui::pos2(r.center().x, r.max.y));
            let q = half.height() / 3.0;
            for i in 0..((half.width() / q).ceil() as i32) {
                for j in 0..3 {
                    let cell = egui::Rect::from_min_size(egui::pos2(half.min.x + i as f32 * q, half.min.y + j as f32 * q), egui::vec2(q, q)).intersect(half);
                    ui.painter().rect_filled(cell, 0.0, Color32::from_gray(if (i + j) % 2 == 0 { 255 } else { 190 }));
                }
            }
            ui.painter().rect_filled(half, 0.0, rgb.gamma_multiply(alpha0));
            ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(r.center().x, r.min.y), r.max), 0.0, rgb);
        } else {
            ui.painter().rect_filled(r, v.corner_radius, rgb);
        }
        ui.painter().rect_stroke(rect.expand(v.expansion), v.corner_radius, (1.0, v.bg_stroke.color), StrokeKind::Inside);
    }
    let before = (*c, alpha0);
    Popup::menu(&resp).id(popup_id).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.spacing_mut().slider_width = 275.0;
        // The picker works in HSVA, kept between frames so that the hue
        // survives grey and black.
        let hid = ui.scope_id().with("hsva");
        // (opacity has its own slider, in percent)
        let cur = [c[0], c[1], c[2], 255];
        let mut hsva = ui.data(|d| d.get_temp::<(Hsva, [u8; 3])>(hid)).filter(|(_, k)| *k == *c).map(|(h, _)| h).unwrap_or_else(|| Hsva::from_srgba_unmultiplied(cur));
        if color_picker_hsva_2d(ui, &mut hsva, Alpha::Opaque) {
            let [r, g, b, _] = hsva.to_srgba_unmultiplied();
            *c = [r, g, b];
        }
        if let Some(a) = a.as_deref_mut() {
            let mut pct = *a * 100.0;
            if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix(" %").text("opacity").fixed_decimals(0)).changed() {
                *a = (pct / 100.0).clamp(0.0, 1.0);
            }
        }
        ui.horizontal(|ui| {
            let al = a.as_deref().copied().unwrap_or(1.0);
            // The text being typed lives in memory while the field has focus.
            let tid = ui.scope_id().with("hex");
            let mut text = ui.data(|d| d.get_temp::<String>(tid)).unwrap_or_else(|| hex(*c, al));
            let r =
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0).font(egui::TextStyle::Monospace)).on_hover_text("Hex #rrggbb (#rrggbbaa with opacity) or r, g, b");
            if r.has_focus() {
                if let Some((v, pa)) = parse(&text) {
                    *c = v;
                    if let (Some(a), Some(pa)) = (a.as_deref_mut(), pa) {
                        *a = pa;
                    }
                }
                ui.data_mut(|d| d.insert_temp(tid, text));
            } else {
                ui.data_mut(|d| d.remove::<String>(tid));
            }
            if ui.button("Copy").on_hover_text("Copy this colour to paste it in another colour").clicked() {
                ui.copy_text(hex(*c, al));
                ui.data_mut(|d| d.insert_temp(store_id(), (*c, a.is_some().then_some(al))));
            }
            // The system clipboard is read only on a click, not every frame.
            if ui.button("Paste").on_hover_text("Set the colour on the clipboard (#rrggbb, #rrggbbaa or r, g, b), or the one copied last here").clicked() {
                if let Some((p, pa)) = pasted(ui) {
                    *c = p;
                    if let Some(a) = a.as_deref_mut() {
                        *a = pa.unwrap_or(1.0);
                    }
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(hid, (hsva, *c)));
    });
    if (*c, a.as_deref().copied().unwrap_or(1.0).clamp(0.0, 1.0)) != before {
        resp.mark_changed();
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::{hex, parse};

    #[test]
    fn parses_colours() {
        assert_eq!(parse("#1f77b4"), Some(([0x1f, 0x77, 0xb4], None)));
        assert_eq!(parse("1F77B4"), Some(([0x1f, 0x77, 0xb4], None)));
        assert_eq!(parse("#fff"), Some(([255, 255, 255], None)));
        assert_eq!(parse("31, 119, 180"), Some(([31, 119, 180], None)));
        assert_eq!(parse("rgb(31, 119, 180)"), Some(([31, 119, 180], None)));
        assert_eq!(parse("1.000, 0.500, 0.000"), Some(([255, 128, 0], None)));
        assert_eq!(parse("1, 0, 0"), Some(([1, 0, 0], None)));
        assert_eq!(parse("300, 0, 0"), None);
        assert_eq!(parse("hello"), None);
        // with opacity
        let (c, a) = parse("#1f77b480").unwrap();
        assert_eq!(c, [0x1f, 0x77, 0xb4]);
        assert!((a.unwrap() - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(parse("31, 119, 180, 255"), Some(([31, 119, 180], Some(1.0))));
        assert_eq!(parse("31, 119, 180, 0.5"), Some(([31, 119, 180], Some(0.5))));
        assert_eq!(parse("1.000, 0.500, 0.000, 0.250"), Some(([255, 128, 0], Some(0.25))));
        // round trip
        assert_eq!(hex([1, 2, 3], 1.0), "#010203");
        let (c, a) = parse(&hex([1, 2, 3], 0.5)).unwrap();
        assert_eq!(c, [1, 2, 3]);
        assert!((a.unwrap() - 0.5).abs() < 0.003);
    }
}
