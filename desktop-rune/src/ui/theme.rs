// Color roles and font metrics from desktop/src/renderer/desk-visual-tokens.css.
use super::*;
#[derive(Clone, Copy)]
pub(super) struct Tokens {
    pub(super) shell: Color,
    pub(super) conversation: Color,
    pub(super) workspace: Color,
    pub(super) rule: Color,
    pub(super) ink: Color,
    pub(super) muted: Color,
    pub(super) hover: Color,
    pub(super) selected: Color,
    pub(super) message: Color,
    pub(super) action: Color,
    pub(super) inverse: Color,
    pub(super) warning: Color,
    pub(super) danger: Color,
    pub(super) surface: Color,
    pub(super) canvas: Color,
    pub(super) elevated: Color,
    pub(super) native_ink: Color,
    pub(super) native_quiet: Color,
    pub(super) icon: Color,
    pub(super) edge: Color,
    pub(super) focus: Color,
    pub(super) dock_edge: Color,
    pub(super) review_surface: Color,
    pub(super) diff_positive: Color,
    pub(super) diff_chunk: Color,
    pub(super) diff_add: Color,
    pub(super) diff_delete: Color,
    pub(super) warning_fg: Color,
    pub(super) warning_edge: Color,
}
pub(super) fn rgb(hex: &str) -> Color {
    rune::hex(hex).expect("Clew visual token")
}
impl Tokens {
    pub(super) fn new(dark: bool) -> Self {
        let c = |light, dark_hex| rgb(if dark { dark_hex } else { light });
        Self {
            shell: c("#f7f9fc", "#23262d"),
            conversation: c("#ffffff", "#1b1d22"),
            workspace: c("#f8f9fb", "#1b1d22"),
            rule: c("#e4e7ec", "#383e48"),
            ink: c("#1d232e", "#e9edf2"),
            muted: c("#555f6f", "#b0bac8"),
            hover: c("#edf0f4", "#303540"),
            selected: c("#e4e9f0", "#394250"),
            message: c("#eef0f4", "#2a2e36"),
            action: c("#242831", "#e6eaf0"),
            inverse: c("#ffffff", "#202329"),
            warning: c("#fff4da", "#332918"),
            danger: c("#a52435", "#ffa3ae"),
            surface: c("#f7f8fa", "#22252a"),
            canvas: c("#fcfcfd", "#1b1d21"),
            elevated: c("#ffffff", "#24272d"),
            native_ink: c("#1d2026", "#e6eaf0"),
            native_quiet: c("#5c6470", "#a9b0bc"),
            icon: c("#4b5463", "#b6bfcc"),
            edge: c("#c1c8d3", "#5a6371"),
            focus: c("#2259c9", "#8cb7ff"),
            dock_edge: c("#e3e6eb", "#363c47"),
            review_surface: c("#f8f9fb", "#242830"),
            diff_positive: c("#246842", "#a0dcb3"),
            diff_chunk: c("#24558f", "#a2ccff"),
            diff_add: c("#eaf5ed", "#23352b"),
            diff_delete: c("#f9edf0", "#3a292e"),
            warning_fg: c("#714809", "#f5c576"),
            warning_edge: c("#dfc48e", "#665334"),
        }
    }
    pub(super) fn kit(self, dark: bool) -> Kit {
        let mut k = Kit::neutral(dark);
        k.c.text_base = self.ink;
        k.c.text_strong = self.ink;
        k.c.text_muted = self.muted;
        k.c.bg_base = self.conversation;
        k.c.bg_deep = self.workspace;
        k.c.border_base = self.rule;
        k.c.surface_base = self.message;
        k.c.scrim = if dark {
            rgb("#06080c").alpha(100. / 255.)
        } else {
            rgb("#172234").alpha(48. / 255.)
        };
        k.metrics.dialog = Some(rune_kit_core::DialogMetrics {
            radius: 14.,
            fill: Some(self.canvas),
            border_width: 1.,
            border_color: Some(self.rule),
            title: Some(font(16., 600.).lh(24.)),
            ..rune_kit_core::DialogMetrics::kit(&k)
        });
        k
    }
}
pub(super) fn font(px: f32, weight: f32) -> TextStyle {
    TextStyle::new(px, weight).lh(if px == 12. || px == 13. {
        18.
    } else if px == 14. {
        20.
    } else {
        (px * 1.5).ceil()
    })
}
pub(super) fn label(s: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(s.into()).font(font(size, weight)).color(color)
}
// The same 24-unit glyph paths shipped in the Electron workbench.
