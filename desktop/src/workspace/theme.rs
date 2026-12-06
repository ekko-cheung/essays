use crate::settings::{Appearance, MarkdownTypography};
use gpui_kit::{
    App, ClipboardItem, FontWeight, HighlightStyle, Hsla, InteractiveElement, MouseButton,
    ParentElement, Pixels, SharedString, StyleRefinement, Styled, Window,
    component::{
        ActiveTheme, Icon, IconName, Sizable, Theme, ThemeMode,
        button::{Button, ButtonVariants},
        highlighter::{HighlightTheme, LanguageRegistry, ThemeStyle},
        text::{TextView, TextViewStyle},
    },
    div, hsla, px, relative, rems, rgb, transparent_black,
};
use std::sync::{Arc, LazyLock, Once};

struct Palette {
    editor: u32,
    list: u32,
    sidebar: u32,
    accent: u32,
    action: u32,
    on_accent: u32,
    danger: u32,
    code_background: u32,
    code_foreground: u32,
    selected_opacity: f32,
}

const DARK_FOREGROUND: Hsla = hsla(0., 0., 1., 0.92);
const DARK_SECONDARY_FOREGROUND: Hsla = hsla(0., 0., 1., 0.60);
const DARK_MUTED_FOREGROUND: Hsla = hsla(0., 0., 1., 0.38);
const DARK_DIVIDER: Hsla = hsla(0., 0., 1., 0.06);
const DARK_INPUT_BORDER: Hsla = hsla(0., 0., 1., 0.08);
const DARK_ACCENT: u32 = 0x5b8def;
const DARK_LIST_HOVER: Hsla = hsla(0., 0., 1., 0.04);
const DARK_SEARCH_BACKGROUND: u32 = 0x15181c;
const DARK_SCROLLBAR_THUMB: Hsla = hsla(0., 0., 1., 0.12);
const DARK_SCROLLBAR_HOVER: Hsla = hsla(0., 0., 1., 0.24);
const METADATA_MAX_SATURATION: f32 = 0.42;

pub(super) const NOTE_LIST_OVERDRAW: Pixels = px(240.);
pub(super) const NOTE_CARD_MARGIN: Pixels = px(8.);
pub(super) const NOTE_CARD_GAP: Pixels = px(4.);
pub(super) const NOTE_CARD_PADDING_X: Pixels = px(14.);
pub(super) const NOTE_CARD_PADDING_Y: Pixels = px(12.);
pub(super) const NOTE_SELECTION_WIDTH: Pixels = px(2.);
pub(super) const SMALL_RADIUS: Pixels = px(6.);
pub(super) const CARD_RADIUS: Pixels = px(8.);
pub(super) const NOTE_TITLE_SIZE: Pixels = px(14.);
pub(super) const NOTE_TITLE_LINE_HEIGHT: Pixels = px(20.);
pub(super) const NOTE_SUMMARY_SIZE: Pixels = px(13.);
pub(super) const NOTE_SUMMARY_LINE_HEIGHT: Pixels = px(17.);
pub(super) const METADATA_SIZE: Pixels = px(11.);
pub(super) const METADATA_LINE_HEIGHT: Pixels = px(15.);
pub(super) const TAG_HEIGHT: Pixels = px(20.);
pub(super) const TAG_PADDING: Pixels = px(6.);
pub(super) const TAG_MAX_WIDTH: Pixels = px(120.);
pub(super) const TAG_FILL_OPACITY: f32 = 0.15;

pub(super) const SIDEBAR_INSET: Pixels = px(8.);
pub(super) const SIDEBAR_ROW_HEIGHT: Pixels = px(33.);
pub(super) const SIDEBAR_ROW_GAP: Pixels = px(2.);
pub(super) const SIDEBAR_ICON_GAP: Pixels = px(4.);
pub(super) const SIDEBAR_SECTION_GAP: Pixels = px(12.);
pub(super) const SIDEBAR_TREE_INDENT: Pixels = px(12.);
pub(super) const SIDEBAR_ACTION_WIDTH: Pixels = px(20.);
pub(super) const SIDEBAR_ROW_TEXT_SIZE: Pixels = px(13.);
pub(super) const SIDEBAR_COUNT_SIZE: Pixels = px(12.);

pub(super) const SEARCH_HEIGHT: Pixels = px(34.);
pub(super) const EMPTY_STATE_ICON_SIZE: Pixels = px(32.);
pub(super) const EMPTY_STATE_LABEL_SIZE: Pixels = px(14.);
pub(super) const EMPTY_STATE_ICON_OPACITY: f32 = 0.30;
pub(super) const EMPTY_STATE_GAP: Pixels = px(12.);
pub(super) const EMPTY_STATE_PADDING: Pixels = px(16.);

const LATIN_UI_FONTS: [&str; 3] = ["Inter", "Segoe UI Variable", "Segoe UI"];
const CJK_UI_FALLBACK: &str = "Microsoft YaHei UI";

pub(super) fn ui_font(cx: &App) -> gpui_kit::Font {
    use std::sync::OnceLock;

    static FALLBACKS: OnceLock<gpui_kit::FontFallbacks> = OnceLock::new();
    let fallbacks = FALLBACKS
        .get_or_init(|| gpui_kit::FontFallbacks::from_fonts(vec![CJK_UI_FALLBACK.to_owned()]));
    gpui_kit::Font {
        fallbacks: Some(fallbacks.clone()),
        ..gpui_kit::font(cx.theme().font_family.clone())
    }
}

const LIGHT: Palette = Palette {
    editor: 0xffffff,
    list: 0xfafbfc,
    sidebar: 0xf2f3f7,
    accent: 0x4f6df5,
    action: 0x405ed8,
    on_accent: 0xffffff,
    danger: 0xc8323c,
    code_background: 0xf6f8fa,
    code_foreground: 0xb4308b,
    selected_opacity: 0.12,
};

const DARK: Palette = Palette {
    editor: 0x1f2329,
    list: 0x1a1d22,
    sidebar: 0x14161a,
    accent: DARK_ACCENT,
    action: DARK_ACCENT,
    on_accent: 0x10131c,
    danger: 0xff6369,
    code_background: 0x272930,
    code_foreground: 0xf08fd0,
    selected_opacity: 0.14,
};

pub(super) fn apply_appearance(appearance: Appearance, window: &mut Window, cx: &mut App) {
    let mode = match appearance {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    Theme::change(mode, Some(window), cx);
    let palette = if mode.is_dark() { &DARK } else { &LIGHT };
    let font_family = cfg!(target_os = "windows").then(|| {
        let installed = cx.text_system().all_font_names();
        LATIN_UI_FONTS
            .into_iter()
            .find(|family| installed.iter().any(|name| name == family))
            .unwrap_or(LATIN_UI_FONTS[2])
    });
    Theme::update(cx, |theme| {
        if let Some(font_family) = font_family {
            theme.font_family = font_family.into();
        }
        theme.radius = SMALL_RADIUS;
        theme.radius_lg = CARD_RADIUS;
        theme.focus_ring = false;
        let colors = &mut theme.colors;
        let accent = Hsla::from(rgb(palette.accent));
        colors.background = rgb(palette.editor).into();
        if mode.is_dark() {
            colors.foreground = DARK_FOREGROUND;
            colors.secondary_foreground = DARK_SECONDARY_FOREGROUND;
            colors.muted_foreground = DARK_MUTED_FOREGROUND;
            colors.border = DARK_DIVIDER;
            colors.input = DARK_INPUT_BORDER;
        } else {
            colors.foreground = rgb(0x1d2129).into();
            colors.secondary_foreground = rgb(0x4e5663).into();
            colors.muted_foreground = rgb(0x626b7b).into();
            colors.border = rgb(0xe6e8ed).into();
            colors.input = colors.border;
        }
        colors.accent = if mode.is_dark() {
            gpui_kit::white().opacity(0.06)
        } else {
            gpui_kit::Hsla::from(rgb(0x0f172a)).opacity(0.05)
        };
        colors.accent_foreground = colors.foreground;
        colors.muted = colors.background.blend(colors.accent);
        colors.secondary = colors.muted;
        colors.primary = rgb(palette.action).into();
        colors.primary_foreground = rgb(palette.on_accent).into();
        colors.primary_hover = colors
            .primary
            .blend(colors.primary_foreground.opacity(0.07));
        colors.primary_active = colors
            .primary
            .blend(colors.primary_foreground.opacity(0.15));
        colors.button_primary = colors.primary;
        colors.button_primary_hover = colors.primary_hover;
        colors.button_primary_active = colors.primary_active;
        colors.button_primary_foreground = colors.primary_foreground;
        colors.ring = accent;
        colors.caret = accent;
        colors.link = colors.primary;
        colors.link_hover = colors.primary_hover;
        colors.link_active = colors.primary_active;
        colors.selection = accent.opacity(0.30);
        colors.danger = rgb(palette.danger).into();
        colors.button_danger = colors.danger;
        colors.button_danger_foreground = if mode.is_dark() {
            rgb(0x1a0b0c).into()
        } else {
            gpui_kit::white()
        };
        colors.button_danger_hover = colors
            .button_danger
            .blend(colors.button_danger_foreground.opacity(0.07));
        colors.button_danger_active = colors
            .button_danger
            .blend(colors.button_danger_foreground.opacity(0.15));
        colors.overlay = Hsla::from(rgb(0x0a0c14)).opacity(0.45);
        colors.scrollbar = transparent_black();
        if mode.is_dark() {
            colors.scrollbar_thumb = DARK_SCROLLBAR_THUMB;
            colors.scrollbar_thumb_hover = DARK_SCROLLBAR_HOVER;
        } else {
            colors.scrollbar_thumb = colors.muted_foreground.opacity(0.40);
            colors.scrollbar_thumb_hover = colors.muted_foreground.opacity(0.65);
        }
        colors.sidebar = rgb(palette.sidebar).into();
        colors.sidebar_foreground = colors.foreground;
        colors.sidebar_border = colors.border;
        colors.sidebar_accent = accent.opacity(palette.selected_opacity);
        colors.sidebar_accent_foreground = colors.foreground;
        colors.list = rgb(palette.list).into();
        colors.list_head = colors.list;
        colors.list_hover = if mode.is_dark() {
            DARK_LIST_HOVER
        } else {
            colors.accent
        };
        colors.list_active = colors.sidebar_accent;
        colors.list_active_border = accent.opacity(0.30);
        colors.tab_bar_segmented = colors.accent;
        colors.tab_active = colors.background;
        colors.tab_active_foreground = colors.foreground;
        colors.tab_foreground = colors.muted_foreground;
        colors.popover = colors.background;
        colors.popover_foreground = colors.foreground;
        colors.table_head = colors.muted;
        colors.table_head_foreground = colors.foreground;
    });
    // The component projects the shared divider color as the active track's border.
    let base = gpui_kit::base::Theme::global_mut(cx);
    let styles = base
        .scrollbar
        .styles()
        .clone()
        .track_active(|style| style.border_color(transparent_black()));
    base.scrollbar = base.scrollbar.clone().with_styles(styles);
}

pub(super) fn search_background(cx: &App) -> Hsla {
    if cx.theme().is_dark() {
        rgb(DARK_SEARCH_BACKGROUND).into()
    } else {
        cx.theme().background
    }
}

pub(super) fn metadata_color(color: &str) -> Option<Hsla> {
    let hex = color.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|value| rgb(value).into())
}

pub(super) fn status_color(color: &str, cx: &App) -> Option<Hsla> {
    metadata_color(color).map(|color| {
        let lightness = if cx.theme().is_dark() {
            color.l.clamp(0.52, 0.64)
        } else {
            color.l.clamp(0.32, 0.48)
        };
        hsla(
            color.h,
            color.s.min(METADATA_MAX_SATURATION),
            lightness,
            color.a,
        )
    })
}

pub(super) fn tag_color(color: &str, cx: &App) -> Hsla {
    let color = metadata_color(color).unwrap_or(cx.theme().muted_foreground);
    let lightness = if cx.theme().is_dark() {
        color.l.clamp(0.70, 0.80)
    } else {
        color.l.clamp(0.22, 0.34)
    };
    hsla(color.h, color.s.min(METADATA_MAX_SATURATION), lightness, 1.)
}

pub(super) fn markdown_code_background(cx: &App) -> Hsla {
    let palette = if cx.theme().is_dark() { &DARK } else { &LIGHT };
    rgb(palette.code_background).into()
}

pub(super) fn markdown_code_border(cx: &App) -> Hsla {
    rgb(if cx.theme().is_dark() {
        0x414650
    } else {
        0xd0d7de
    })
    .into()
}

pub(super) fn register_code_highlighting() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        let registry = LanguageRegistry::singleton();
        if let Some(mut language) = registry.language("go") {
            // Color generic delimiters like their types without coloring ordinary subscripts.
            language.highlights = format!(
                r#"
(type_parameter_list ["[" "]"] @type)
(type_parameter_declaration name: (identifier) @type)
(type_arguments ["[" "]"] @type)
{}"#,
                language.highlights
            )
            .into();
            registry.register("go", &language);
        }
    });
}

pub(super) fn markdown_code_theme(dark: bool) -> Arc<HighlightTheme> {
    static LIGHT: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| code_theme(false));
    static DARK: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| code_theme(true));
    if dark { DARK.clone() } else { LIGHT.clone() }
}

fn code_theme(dark: bool) -> Arc<HighlightTheme> {
    let base = if dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let mut theme = (*base).clone();
    let token = |light, dark_color| -> Option<ThemeStyle> {
        let color: Hsla = rgb(if dark { dark_color } else { light }).into();
        Some(
            serde_json::from_value(serde_json::json!({ "color": color }))
                .expect("valid code token color"),
        )
    };
    let syntax = &mut theme.style.syntax;
    syntax.comment = token(0x6a737d, 0x909aa5);
    syntax.comment_doc = syntax.comment;
    syntax.keyword = token(0x8250df, 0xd2a8ff);
    syntax.function = token(0x0550ae, 0x79c0ff);
    syntax.type_ = token(0x953800, 0xffa657);
    syntax.constructor = syntax.type_;
    syntax.string = token(0x116329, 0x8ddb8c);
    syntax.number = token(0xa12b18, 0xff938a);
    syntax.boolean = syntax.number;
    syntax.constant = syntax.number;
    syntax.variable = token(0x24292f, 0xe6edf3);
    syntax.property = syntax.variable;
    theme.name = if dark {
        "Essays Code Dark"
    } else {
        "Essays Code Light"
    }
    .into();
    Arc::new(theme)
}

pub(super) fn code_toolbar(
    language: Option<SharedString>,
    code: SharedString,
    cx: &App,
) -> gpui_kit::Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(theme.muted_foreground)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .children(language.filter(|label| !label.is_empty()))
        .child(
            Button::new("copy-code")
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::Copy).size(px(12.)))
                .tooltip("Copy code")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                }),
        )
}

pub(super) fn style_markdown_editor<E: Styled>(editor: E, typography: &MarkdownTypography) -> E {
    with_markdown_family(
        editor
            .text_size(px(f32::from(typography.font_size())))
            .line_height(relative(1.5)),
        typography,
    )
}

fn with_markdown_family<E: Styled>(element: E, typography: &MarkdownTypography) -> E {
    match &typography.font_family {
        Some(font) => element.font_family(font.clone()),
        None => element,
    }
}

pub(super) fn style_markdown_preview(
    preview: TextView,
    typography: &MarkdownTypography,
    cx: &App,
) -> TextView {
    let theme = cx.theme();
    let palette = if theme.is_dark() { &DARK } else { &LIGHT };
    let code_bg = markdown_code_background(cx);
    let font_size = px(f32::from(typography.font_size()));
    let code_size = font_size * 0.9;
    let style = TextViewStyle {
        highlight_theme: markdown_code_theme(theme.is_dark()),
        heading_base_font_size: font_size * 0.875,
        ..TextViewStyle::default()
    }
    .paragraph_gap(rems(1.))
    .heading_font_size(|level, base| {
        base * match level {
            1 => 2.15,
            2 => 1.65,
            3 => 1.35,
            4 => 1.15,
            5 => 1.05,
            _ => 1.,
        }
    })
    .code_block(
        StyleRefinement::default()
            .bg(code_bg)
            .border_1()
            .border_color(markdown_code_border(cx))
            .rounded(px(6.))
            .px(px(20.))
            .pt(px(34.))
            .pb(px(16.))
            .line_height(relative(1.55))
            .text_size(code_size),
    )
    .inline_code(HighlightStyle {
        color: Some(rgb(palette.code_foreground).into()),
        background_color: Some(code_bg),
        ..Default::default()
    })
    .table_head(
        StyleRefinement::default()
            .bg(theme.muted)
            .font_weight(FontWeight::SEMIBOLD),
    )
    .table_cell(StyleRefinement::default().text_size(font_size));
    with_markdown_family(preview, typography)
        .style(style)
        .code_block_actions(|block, _, cx| code_toolbar(block.lang(), block.code(), cx))
        .text_size(font_size)
        .line_height(relative(1.6))
        .inline_code_style(with_markdown_family(
            StyleRefinement::default()
                .rounded(SMALL_RADIUS)
                .px_1()
                .text_size(code_size),
            typography,
        ))
        .list_style(
            StyleRefinement::default()
                .text_color(theme.link)
                .text_size(font_size),
        )
        .blockquote_style(
            StyleRefinement::default()
                .bg(theme.ring.opacity(0.06))
                .border_l_2()
                .border_color(theme.ring.opacity(0.65))
                .rounded_tr(SMALL_RADIUS)
                .rounded_br(SMALL_RADIUS)
                .px_4()
                .py_3()
                .text_color(theme.secondary_foreground),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CopyToolbar;

    impl gpui::Render for CopyToolbar {
        fn render(
            &mut self,
            _: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
                .size_full()
                .child(code_toolbar(None, "\treturn nil".into(), cx))
        }
    }

    #[gpui::test]
    fn code_toolbar_copies_literal_code(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| CopyToolbar);
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let position = gpui::point(px(8.), px(8.));
        cx.simulate_mouse_move(position, None, gpui::Modifiers::default());
        cx.simulate_click(position, gpui::Modifiers::default());
        cx.update(|_, cx| {
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied.as_deref(), Some("\treturn nil"));
        });
    }
}
