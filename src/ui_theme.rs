//! Shared look for every menu screen: fonts, palette and widgets.
//!
//! - Fonts (SIL Open Font License, `assets/fonts/`): **Orbitron** for
//!   display titles, **Rajdhani** for everything else. Rajdhani replaces
//!   Bevy's built-in default font, so every `Text` in the game picks it
//!   up without each screen having to ask for it. The fonts are compiled
//!   in, so the very first frame (the splash) already has them.
//! - Palette: deep-space navy panels, cyan accent, amber highlight, and
//!   one colour per player slot.
//! - [`GlowButton`]: a button whose border lights up and glows on hover
//!   and brightens when pressed (`animate_glow_buttons`).

use bevy::prelude::*;
use bevy::ui::{BoxShadow, ShadowStyle};

const DISPLAY_TTF: &[u8] = include_bytes!("../assets/fonts/Orbitron-Variable.ttf");
const BODY_TTF: &[u8] = include_bytes!("../assets/fonts/Rajdhani-SemiBold.ttf");
const BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Rajdhani-Bold.ttf");

/// Background behind full-screen menus (lets the starfield show through).
pub const SCREEN_BG: Color = Color::srgba(0.010, 0.015, 0.040, 0.80);
/// Card / panel fill.
pub const PANEL: Color = Color::srgba(0.035, 0.060, 0.120, 0.88);
/// Slightly lighter panel for nested blocks.
pub const PANEL_HI: Color = Color::srgba(0.060, 0.095, 0.180, 0.92);
/// Hairline borders.
pub const LINE: Color = Color::srgba(0.45, 0.75, 1.0, 0.28);
/// Primary accent (cyan).
pub const ACCENT: Color = Color::srgb(0.31, 0.82, 1.0);
/// Highlight (amber): selection, costs, warnings.
pub const AMBER: Color = Color::srgb(1.0, 0.72, 0.28);
/// Body text.
pub const TEXT: Color = Color::srgb(0.88, 0.93, 1.0);
/// Secondary text.
pub const TEXT_DIM: Color = Color::srgba(0.66, 0.74, 0.88, 0.85);
/// Faint text (hints, footers).
pub const TEXT_FAINT: Color = Color::srgba(0.55, 0.62, 0.76, 0.65);

/// One colour per player slot (P1 cyan, P2 orange, P3 green, P4 violet).
pub const PLAYER_COLORS: [Color; 4] = [
    Color::srgb(0.31, 0.82, 1.0),
    Color::srgb(1.0, 0.55, 0.30),
    Color::srgb(0.45, 0.92, 0.50),
    Color::srgb(0.78, 0.55, 1.0),
];

pub fn player_color(slot: usize) -> Color {
    PLAYER_COLORS[slot.min(3)]
}

/// Font handles. The body font is also installed as Bevy's default font.
#[derive(Resource, Clone)]
pub struct UiFonts {
    pub display: Handle<Font>,
    pub body: Handle<Font>,
    pub bold: Handle<Font>,
}

impl UiFonts {
    /// Orbitron at `size`, heavy weight (variable font).
    pub fn display(&self, size: f32) -> TextFont {
        TextFont {
            font: self.display.clone(),
            font_size: size,
            weight: bevy::text::FontWeight(800),
            ..default()
        }
    }
    /// Orbitron at a regular weight (labels, small caps headings).
    pub fn display_light(&self, size: f32) -> TextFont {
        TextFont {
            font: self.display.clone(),
            font_size: size,
            weight: bevy::text::FontWeight(500),
            ..default()
        }
    }
    pub fn body(&self, size: f32) -> TextFont {
        TextFont { font: self.body.clone(), font_size: size, ..default() }
    }
    pub fn bold(&self, size: f32) -> TextFont {
        TextFont { font: self.bold.clone(), font_size: size, ..default() }
    }
}

pub struct UiThemePlugin;

impl Plugin for UiThemePlugin {
    fn build(&self, app: &mut App) {
        let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();
        let body = Font::try_from_bytes(BODY_TTF.to_vec()).expect("embedded body font");
        let ui_fonts = UiFonts {
            display: fonts.add(Font::try_from_bytes(DISPLAY_TTF.to_vec()).expect("embedded display font")),
            body: fonts.add(body),
            bold: fonts.add(Font::try_from_bytes(BOLD_TTF.to_vec()).expect("embedded bold font")),
        };
        app.insert_resource(ui_fonts)
            // Replace Bevy's built-in default font so every Text uses
            // ours. In Startup, after every plugin has finished building
            // (the text plugin installs its own default before that).
            .add_systems(Startup, |mut fonts: ResMut<Assets<Font>>| {
                if let Ok(f) = Font::try_from_bytes(BODY_TTF.to_vec()) {
                    let _ = fonts.insert(Handle::<Font>::default().id(), f);
                }
            })
            .add_systems(Update, (animate_glow_buttons, animate_pulse));
    }
}

/// A themed button: idle = faint border; hover = accent border + glow;
/// pressed = brighter fill. `accent` is usually [`ACCENT`] or a player
/// colour. `selected` keeps the hover look on (used for toggles/tabs).
#[derive(Component, Clone, Copy)]
pub struct GlowButton {
    pub accent: Color,
    pub fill: Color,
    pub selected: bool,
}

impl GlowButton {
    pub fn new(accent: Color) -> Self {
        Self { accent, fill: PANEL, selected: false }
    }
}

fn with_alpha(c: Color, a: f32) -> Color {
    c.with_alpha(a)
}

/// Glow shadow for a highlighted element.
pub fn glow(color: Color, blur: f32) -> BoxShadow {
    BoxShadow(vec![ShadowStyle {
        color: with_alpha(color, 0.55),
        x_offset: Val::Px(0.0),
        y_offset: Val::Px(0.0),
        spread_radius: Val::Px(1.0),
        blur_radius: Val::Px(blur),
    }])
}

pub fn no_glow() -> BoxShadow {
    BoxShadow(vec![])
}

/// Visual state for a glow button.
pub fn style_button(
    b: &GlowButton,
    interaction: Interaction,
    bg: &mut BackgroundColor,
    border: &mut BorderColor,
    shadow: &mut BoxShadow,
) {
    let lit = b.selected || interaction != Interaction::None;
    *border = BorderColor::all(if lit { b.accent } else { with_alpha(b.accent, 0.35) });
    *shadow = if lit { glow(b.accent, if interaction == Interaction::Pressed { 22.0 } else { 14.0 }) } else { no_glow() };
    let fill = b.fill.to_srgba();
    let boost = match interaction {
        Interaction::Pressed => 0.16,
        Interaction::Hovered => 0.07,
        Interaction::None if b.selected => 0.05,
        Interaction::None => 0.0,
    };
    let a = b.accent.to_srgba();
    bg.0 = Color::srgba(
        fill.red + (a.red - fill.red) * boost,
        fill.green + (a.green - fill.green) * boost,
        fill.blue + (a.blue - fill.blue) * boost,
        fill.alpha,
    );
}

fn animate_glow_buttons(
    mut q: Query<
        (&GlowButton, &Interaction, &mut BackgroundColor, &mut BorderColor, &mut BoxShadow),
        Or<(Changed<Interaction>, Changed<GlowButton>)>,
    >,
) {
    for (b, i, mut bg, mut border, mut shadow) in &mut q {
        style_button(b, *i, &mut bg, &mut border, &mut shadow);
    }
}

/// The components a glow button needs, in their idle state.
pub fn glow_button_bundle(b: GlowButton, node: Node) -> impl Bundle {
    (
        Button,
        b,
        node,
        BackgroundColor(b.fill),
        BorderColor::all(with_alpha(b.accent, 0.35)),
        no_glow(),
    )
}

/// Spawn a glow button with a centred text label; returns its entity so
/// callers can add their action component.
pub fn spawn_text_button(
    parent: &mut ChildSpawnerCommands,
    fonts: &UiFonts,
    extra: impl Bundle,
    label: &str,
    accent: Color,
    width: Val,
    height: f32,
    font_size: f32,
) -> Entity {
    parent
        .spawn((
            glow_button_bundle(
                GlowButton::new(accent),
                Node {
                    width,
                    height: Val::Px(height),
                    padding: UiRect::horizontal(Val::Px(14.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
            ),
            extra,
        ))
        .with_children(|b| {
            b.spawn((Text::new(label.to_string()), fonts.bold(font_size), TextColor(TEXT)));
        })
        .id()
}

/// Text that gently pulses its alpha (e.g. "PRESS ANY KEY").
#[derive(Component)]
pub struct Pulse {
    pub speed: f32,
    pub min: f32,
}

fn animate_pulse(time: Res<Time<Real>>, mut q: Query<(&Pulse, &mut TextColor)>) {
    let t = time.elapsed_secs();
    for (p, mut c) in &mut q {
        let k = 0.5 + 0.5 * (t * p.speed).sin();
        c.0 = c.0.with_alpha(p.min + (1.0 - p.min) * k);
    }
}

/// Section heading: small Orbitron caps in the accent colour.
pub fn heading(parent: &mut ChildSpawnerCommands, fonts: &UiFonts, label: &str, size: f32, color: Color) {
    parent.spawn((Text::new(label.to_string()), fonts.display_light(size), TextColor(color)));
}

/// Window-height scale shared by the menu screens (1.0 at 720 px tall).
pub fn ui_scale(windows: &Query<&Window>) -> f32 {
    let (w, h) = windows.single().map(|w| (w.width(), w.height())).unwrap_or((1280.0, 720.0));
    // Fit the shorter constraint, but never so small the text can't be
    // read on a phone (screens scroll instead).
    (h / 720.0).min(w / 1100.0).clamp(0.68, 1.25)
}

/// Narrow, tall window (phone held upright).
pub fn is_portrait(windows: &Query<&Window>) -> bool {
    windows.single().map(|w| w.width() < w.height()).unwrap_or(false)
}
