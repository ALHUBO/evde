use iced::theme::Palette;
use iced::theme::palette::{Extended, Pair, Secondary};
use iced::widget::container;
use iced::{Color, Theme, border};

// Tailwind CSS color tokens converted from OKLCH to sRGB for Iced.
const SLATE_950: Color = Color::from_rgb8(2, 6, 24);
const SLATE_100: Color = Color::from_rgb8(241, 245, 249);
const OLIVE_800: Color = Color::from_rgb8(43, 43, 34);
const OLIVE_700: Color = Color::from_rgb8(71, 71, 57);
const OLIVE_600: Color = Color::from_rgb8(91, 91, 75);
const OLIVE_300: Color = Color::from_rgb8(216, 216, 208);
const OLIVE_200: Color = Color::from_rgb8(232, 232, 227);
const LIME_400: Color = Color::from_rgb8(154, 230, 0);
const LIME_300: Color = Color::from_rgb8(187, 244, 81);

pub fn app_theme() -> Theme {
    Theme::custom_with_fn(
        "EnvironmentX",
        Palette {
            background: SLATE_950,
            text: SLATE_100,
            primary: LIME_400,
            success: LIME_300,
            warning: OLIVE_300,
            danger: OLIVE_200,
        },
        |palette| {
            let mut colors = Extended::generate(palette);
            colors.primary.base = Pair::new(LIME_400, SLATE_950);
            colors.primary.strong = Pair::new(LIME_300, SLATE_950);
            colors.secondary = Secondary {
                weak: Pair::new(OLIVE_800, SLATE_100),
                base: Pair::new(OLIVE_700, SLATE_100),
                strong: Pair::new(OLIVE_600, SLATE_100),
            };
            colors
        },
    )
}

pub fn panel(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(OLIVE_800.into()),
        border: border::rounded(12).color(OLIVE_700).width(1),
        ..container::Style::default()
    }
}
