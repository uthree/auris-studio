//! Opaque Glass colours for frontends using a different GPUI ABI.
//! The desktop theme test checks these packed RGB values against Atelier.

#[derive(Clone, Copy)]
pub(crate) struct GlassPalette {
    pub(crate) background: u32,
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) raised: u32,
    pub(crate) accent: u32,
    pub(crate) on_accent: u32,
    pub(crate) surface: u32,
    pub(crate) soft: u32,
}

impl GlassPalette {
    pub(crate) fn new(dark: bool) -> Self {
        let [
            background,
            text,
            muted,
            raised,
            accent,
            on_accent,
            surface,
            soft,
        ] = if dark {
            [
                0x16161a, 0xf5f5f7, 0xa8a8b0, 0x2a2a30, 0x0a84ff, 0x0e0e11, 0x1e1e23, 0x1b2c42,
            ]
        } else {
            [
                0xf5f5f7, 0x1d1d1f, 0x5e5e66, 0xffffff, 0x0071e3, 0xffffff, 0xffffff, 0xdbebfb,
            ]
        };
        Self {
            background,
            text,
            muted,
            raised,
            accent,
            on_accent,
            surface,
            soft,
        }
    }
}
