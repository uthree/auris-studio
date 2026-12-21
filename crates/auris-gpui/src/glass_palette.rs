//! Opaque Glass colours for frontends using a different GPUI ABI.
//! The desktop theme test checks these packed RGB values against Atelier.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlassPalette {
    pub(crate) background: u32,
    pub(crate) text: u32,
    pub(crate) muted: u32,
    pub(crate) raised: u32,
    pub(crate) accent: u32,
    pub(crate) on_accent: u32,
    pub(crate) surface: u32,
    pub(crate) soft: u32,
    pub(crate) sunken: u32,
    pub(crate) black_row: u32,
    pub(crate) grid_bar: u32,
    pub(crate) grid_beat: u32,
    pub(crate) grid_subdivision: u32,
    pub(crate) border: u32,
    pub(crate) accent_text: u32,
    pub(crate) warning: u32,
    pub(crate) danger: u32,
    pub(crate) success: u32,
    pub(crate) selected: u32,
    pub(crate) playhead: u32,
}

impl GlassPalette {
    pub(crate) const fn new(dark: bool) -> Self {
        if dark {
            Self {
                background: 0x16161a,
                text: 0xf5f5f7,
                muted: 0xa8a8b0,
                raised: 0x2a2a30,
                accent: 0x0a84ff,
                on_accent: 0x0e0e11,
                surface: 0x1e1e23,
                soft: 0x1b2c42,
                sunken: 0x111114,
                black_row: 0x161619,
                grid_bar: 0x2d2d30,
                grid_beat: 0x1c1c1f,
                grid_subdivision: 0x161619,
                border: 0x47474b,
                accent_text: 0x59acff,
                warning: 0xffd60a,
                danger: 0xff7f77,
                success: 0x30d158,
                selected: 0x183d65,
                playhead: 0xff7f77,
            }
        } else {
            Self {
                background: 0xf5f5f7,
                text: 0x1d1d1f,
                muted: 0x5e5e66,
                raised: 0xffffff,
                accent: 0x0071e3,
                on_accent: 0xffffff,
                surface: 0xffffff,
                soft: 0xdbebfb,
                sunken: 0xf4f4f4,
                black_row: 0xeeeeee,
                grid_bar: 0xd1d1d1,
                grid_beat: 0xe5e5e5,
                grid_subdivision: 0xececec,
                border: 0xc7c7c7,
                accent_text: 0x006bd8,
                warning: 0xb25000,
                danger: 0xd70015,
                success: 0x217e38,
                selected: 0xb3d4f7,
                playhead: 0xd70015,
            }
        }
    }

    // Destructive and solo controls need distinct fills beneath the normal label ink.
    fn wash(self, signal: u32) -> u32 {
        let channel = |shift: u32| {
            let base = (self.surface >> shift) & 255;
            let tint = (signal >> shift) & 255;
            ((3 * base + tint) / 4) << shift
        };
        channel(16) | channel(8) | channel(0)
    }

    pub(crate) fn warning_soft(self) -> u32 {
        self.wash(self.warning)
    }
    pub(crate) fn danger_soft(self) -> u32 {
        self.wash(self.danger)
    }
}
