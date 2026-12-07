//! Colour maps for colour-coded plots (scatter colours, contours, heat
//! maps): matplotlib's perceptually uniform maps viridis, plasma, inferno,
//! magma and cividis (van der Walt & Smith, 2015; Nuñez et al., 2018,
//! PLOS ONE 13(7) e0199239), the diverging coolwarm (Moreland, 2009, ISVC)
//! and two single-hue maps for print. Each is stored as evenly spaced
//! samples of the published map and interpolated linearly in sRGB; the
//! Python export names the same matplotlib map, so both agree.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Cmap {
    #[default]
    Viridis,
    Plasma,
    Inferno,
    Magma,
    Cividis,
    Coolwarm,
    Greys,
    Blues,
    Reds,
}

impl Cmap {
    pub const ALL: [Cmap; 9] = [Cmap::Viridis, Cmap::Plasma, Cmap::Inferno, Cmap::Magma, Cmap::Cividis, Cmap::Coolwarm, Cmap::Greys, Cmap::Blues, Cmap::Reds];

    pub fn label(self) -> &'static str {
        match self {
            Cmap::Viridis => "viridis",
            Cmap::Plasma => "plasma",
            Cmap::Inferno => "inferno",
            Cmap::Magma => "magma",
            Cmap::Cividis => "cividis (colour-blind safe)",
            Cmap::Coolwarm => "coolwarm (diverging)",
            Cmap::Greys => "greys (print)",
            Cmap::Blues => "blues",
            Cmap::Reds => "reds",
        }
    }

    /// matplotlib's name of the map.
    pub fn py(self) -> &'static str {
        match self {
            Cmap::Viridis => "viridis",
            Cmap::Plasma => "plasma",
            Cmap::Inferno => "inferno",
            Cmap::Magma => "magma",
            Cmap::Cividis => "cividis",
            Cmap::Coolwarm => "coolwarm",
            Cmap::Greys => "Greys",
            Cmap::Blues => "Blues",
            Cmap::Reds => "Reds",
        }
    }

    fn stops(self) -> &'static [u32] {
        match self {
            Cmap::Viridis => &[0x440154, 0x482475, 0x414487, 0x355f8d, 0x2a788e, 0x21918c, 0x22a884, 0x44bf70, 0x7ad151, 0xbddf26, 0xfde725],
            Cmap::Plasma => &[0x0d0887, 0x41049d, 0x6a00a8, 0x8f0da4, 0xb12a90, 0xcc4778, 0xe16462, 0xf2844b, 0xfca636, 0xfcce25, 0xf0f921],
            Cmap::Inferno => &[0x000004, 0x160b39, 0x420a68, 0x6a176e, 0x932667, 0xbc3754, 0xdd513a, 0xf37819, 0xfca50a, 0xf6d746, 0xfcffa4],
            Cmap::Magma => &[0x000004, 0x140e36, 0x3b0f70, 0x641a80, 0x8c2981, 0xb73779, 0xde4968, 0xf7705c, 0xfe9f6d, 0xfecf92, 0xfcfdbf],
            Cmap::Cividis => &[0x00224e, 0x123570, 0x3b496c, 0x575d6d, 0x707173, 0x8a8678, 0xa59c74, 0xc3b369, 0xe1cc55, 0xfee838],
            Cmap::Coolwarm => &[0x3b4cc0, 0x5977e3, 0x7b9ff9, 0x9ebeff, 0xc0d4f5, 0xdddcdc, 0xf2cbb7, 0xf7ac8e, 0xee8468, 0xd65244, 0xb40426],
            Cmap::Greys => &[0xffffff, 0xf0f0f0, 0xd9d9d9, 0xbdbdbd, 0x969696, 0x737373, 0x525252, 0x252525, 0x000000],
            Cmap::Blues => &[0xf7fbff, 0xdeebf7, 0xc6dbef, 0x9ecae1, 0x6baed6, 0x4292c6, 0x2171b5, 0x08519c, 0x08306b],
            Cmap::Reds => &[0xfff5f0, 0xfee0d2, 0xfcbba1, 0xfc9272, 0xfb6a4a, 0xef3b2c, 0xcb181d, 0xa50f15, 0x67000d],
        }
    }

    /// Colour at `t` in [0, 1] (clamped); `rev` reverses the map.
    pub fn at(self, t: f64, rev: bool) -> [u8; 3] {
        let s = self.stops();
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let t = if rev { 1.0 - t } else { t };
        let f = t * (s.len() - 1) as f64;
        let i = (f.floor() as usize).min(s.len() - 2);
        let u = f - i as f64;
        let c = |v: u32, k: u32| ((v >> (16 - 8 * k)) & 0xff) as f64;
        let mut out = [0u8; 3];
        for (k, o) in out.iter_mut().enumerate() {
            *o = (c(s[i], k as u32) * (1.0 - u) + c(s[i + 1], k as u32) * u).round() as u8;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_and_middle() {
        assert_eq!(Cmap::Viridis.at(0.0, false), [0x44, 0x01, 0x54]);
        assert_eq!(Cmap::Viridis.at(1.0, false), [0xfd, 0xe7, 0x25]);
        assert_eq!(Cmap::Viridis.at(1.0, true), [0x44, 0x01, 0x54]);
        assert_eq!(Cmap::Viridis.at(0.5, false), [0x21, 0x91, 0x8c]);
        assert_eq!(Cmap::Greys.at(-3.0, false), [255, 255, 255]);
    }
}
