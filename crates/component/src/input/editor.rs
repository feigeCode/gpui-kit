use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, DefiniteLength, Entity, Hsla, IntoElement, RenderOnce, SharedString, StyleRefinement,
    Styled, Window, prelude::FluentBuilder as _, relative,
};

use super::{EditorState, GutterStyle, Input};
use crate::highlighter::HighlightTheme;
use crate::native_menu::NativeMenu;
use crate::{ActiveTheme as _, RoleOverride, Sizable, Size, StyledExt as _};

/// A code editor takes its rows from the font, so that a smaller or larger
/// font keeps its leading in proportion.
const EDITOR_LINE_HEIGHT: f32 = 1.5;

/// Colours an application projects onto a code editor, winning over the ones
/// the active theme would supply.
///
/// Every field is optional and only the ones that are set take effect. The
/// rest of the palette — fold icons, diagnostic colours, the caret when it is
/// left unset — keeps coming from the theme, so overriding a palette does not
/// mean reimplementing the control. This is what a host paints with when it
/// wants an editor to follow a palette other than the application theme's,
/// such as a terminal theme: the surfaces read from one source, not two.
#[derive(Clone, Default)]
pub struct EditorStyleOverrides {
    /// Glyph colour for ordinary text.
    pub foreground: Option<Hsla>,
    /// Glyph colour for secondary text: line numbers, folding marks, hints.
    pub muted_foreground: Option<Hsla>,
    /// The editable surface behind the text.
    pub background: Option<Hsla>,
    /// Borders drawn around the editing surface.
    pub border: Option<Hsla>,
    /// Highlight behind selected text.
    pub selection: Option<Hsla>,
    /// The caret. Defaults to the theme's caret, not to `foreground`.
    pub caret: Option<Hsla>,
    /// Syntax colours. A host that has already picked a palette for its
    /// surface supplies one here so tokens and background agree.
    pub highlight_styles: Option<Arc<HighlightTheme>>,
    /// Fill behind the line the caret sits on.
    pub editor_active_line: Option<Hsla>,
    /// Fill behind the line-number gutter.
    ///
    /// Set this whenever `background` differs from the theme's, otherwise the
    /// gutter keeps painting in the theme's colour and the editor reads as two
    /// surfaces stacked side by side.
    pub editor_gutter_background: Option<Hsla>,
    /// Colour for invisible characters.
    pub editor_invisible: Option<Hsla>,
}

impl EditorStyleOverrides {
    /// Project only the fields that were set onto `style`.
    ///
    /// Everything left unset keeps the value `style` already carries, which is
    /// how the component-supplied parts of the look (fold icon renderer,
    /// diagnostics) survive an application palette.
    pub(crate) fn apply_to(&self, style: &mut gpui_base::input::InputEditorStyle) {
        let set = |target: &mut Hsla, value: Option<Hsla>| {
            if let Some(value) = value {
                *target = value;
            }
        };

        set(&mut style.foreground, self.foreground);
        set(&mut style.muted_foreground, self.muted_foreground);
        set(&mut style.background, self.background);
        set(&mut style.border, self.border);
        set(&mut style.selection, self.selection);
        set(&mut style.caret, self.caret);
        if let Some(highlight_styles) = self.highlight_styles.as_ref() {
            style.highlight_styles = highlight_styles.clone();
        }
        if let Some(active_line) = self.editor_active_line {
            style.editor_active_line = Some(active_line);
        }
        if let Some(gutter) = self.editor_gutter_background {
            style.editor_gutter_background = Some(gutter);
        }
        if let Some(invisible) = self.editor_invisible {
            style.editor_invisible = Some(invisible);
        }
    }
}

/// A styled source-code editor.
#[derive(IntoElement)]
pub struct Editor {
    state: Entity<EditorState>,
    gutter_style: GutterStyle,
    style: StyleRefinement,
    size: Size,
    height: Option<DefiniteLength>,
    appearance: bool,
    bordered: bool,
    disabled: bool,
    readonly: bool,
    tab_index: isize,
    role: RoleOverride,
    aria_label: Option<SharedString>,

    /// An optional context menu builder to allow a custom context menu.
    ///
    /// If set, this overrides the built-in context menu.
    context_menu_builder: Option<Rc<dyn Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu>>,

    /// An optional palette that wins over the theme-derived one.
    editor_style: Option<EditorStyleOverrides>,
    paste_handler: Option<Rc<dyn Fn(&gpui::ClipboardItem, &mut Window, &mut App) -> bool>>,
}

impl Editor {
    pub fn new(state: &Entity<EditorState>) -> Self {
        Self {
            state: state.clone(),
            gutter_style: GutterStyle::default(),
            style: StyleRefinement::default(),
            size: Size::default(),
            height: None,
            appearance: true,
            bordered: true,
            disabled: false,
            readonly: false,
            tab_index: 0,
            role: RoleOverride::default(),
            aria_label: None,
            context_menu_builder: None,
            editor_style: None,
            paste_handler: None,
        }
    }

    /// Overrides specified line-number properties for this editor.
    ///
    /// Omitting this on a later render restores the inherited defaults.
    pub fn gutter_style(mut self, style: GutterStyle) -> Self {
        self.gutter_style.apply_overrides(style);
        self
    }

    pub fn h(mut self, height: impl Into<DefiniteLength>) -> Self {
        self.height = Some(height.into());
        self
    }

    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set the editor to read-only, default is `false`.
    ///
    /// Unlike [`Self::disabled`], a read-only editor keeps the normal appearance
    /// and still can be focused, selected and copied, it only rejects the changes
    /// made by the user.
    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn tab_index(mut self, index: isize) -> Self {
        self.tab_index = index;
        self
    }

    pub fn role(mut self, role: impl Into<RoleOverride>) -> Self {
        self.role = role.into();
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Replace the built-in context menu shown on right-click.
    ///
    /// The closure receives an empty menu and returns the one to show, so it
    /// decides entirely what appears — the default items are not added, unless
    /// it adds them with [`super::default_context_menu`]. It shows only while
    /// the state's context menu is enabled, which is the default. Read the
    /// state's `context_menu_hit()` to tell a right-click on the gutter from one
    /// on the text.
    pub fn context_menu(
        mut self,
        f: impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static,
    ) -> Self {
        self.context_menu_builder = Some(Rc::new(f));
        self
    }

    /// Paint this editor with a palette of the caller's choosing.
    ///
    /// Only the fields set on `style` win over the active theme; the rest of
    /// the look keeps coming from it. Callers that want the editor to follow,
    /// say, a terminal theme supply the fields that make up a surface —
    /// background, foreground, gutter and active line, plus syntax colours —
    /// and leave the component-owned parts alone.
    pub fn editor_style(mut self, style: EditorStyleOverrides) -> Self {
        self.editor_style = Some(style);
        self
    }

    /// Intercept paste payloads (images, files) before the default text insertion.
    ///
    /// `true` consumes the paste so nothing is inserted, `false` falls through
    /// to `clipboard.text()`. Copied files arrive as `ExternalPaths` through
    /// the same hook. On web the clipboard reads `None`; image paste needs
    /// async clipboard access and is out of scope.
    pub fn on_paste(
        mut self,
        handler: impl Fn(&gpui::ClipboardItem, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.paste_handler = Some(Rc::new(handler));
        self
    }
}

/// Match the padding and density of Input and Textarea in the same form by
/// applying the same size tier. The editor keeps its independently configured
/// code font size and line height.
impl Sizable for Editor {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for Editor {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Editor {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        Input::from_state(self.state.clone())
            .gutter_style(self.gutter_style)
            // Source code wants a monospace font at a code size, and rows that
            // follow that size. These come first so that a text style set on
            // this editor refines over them: `.text_sm()` and `.font_family()`
            // keep working.
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .line_height(relative(EDITOR_LINE_HEIGHT))
            .with_size(self.size)
            .appearance(self.appearance)
            .bordered(self.bordered)
            .focus_bordered(false)
            .disabled(self.disabled)
            .readonly(self.readonly)
            .tab_index(self.tab_index)
            .role(self.role)
            .when_some(self.height, |this, height| this.h(height))
            .when_some(self.aria_label, |this, label| this.aria_label(label))
            .when_some(self.context_menu_builder, |this, build| {
                this.context_menu(move |menu, window, cx| build(menu, window, cx))
            })
            .when_some(self.editor_style, |this, style| this.editor_style(style))
            .when_some(self.paste_handler, |this, handler| {
                this.on_paste(move |item, window, cx| handler(item, window, cx))
            })
            .refine_style(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{
        EditorState, GutterColumn, InputHit, InputHitArea, SelectAll, default_context_menu,
    };
    use gpui::{
        AppContext as _, Context, InteractiveElement as _, ParentElement as _, Pixels, Render,
        TestAppContext, VisualTestContext, div, px, rems,
    };
    use gpui_base::input::{InputEditorStyle, SharedHighlightStyleResolver};

    /// Renders one editor with an optional host palette and returns the style
    /// that actually reached its state.
    fn rendered_editor_style(
        cx: &mut TestAppContext,
        overrides: Option<EditorStyleOverrides>,
    ) -> InputEditorStyle {
        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value("fn main() {}"));
            state = Some(editor.clone());
            OverridesHarness {
                state: editor,
                overrides,
            }
        });
        let state = state.unwrap();
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));

        cx.read(|cx| state.read(cx).editor_style().clone())
    }

    struct OverridesHarness {
        state: Entity<EditorState>,
        overrides: Option<EditorStyleOverrides>,
    }

    impl Render for OverridesHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let editor = match self.overrides.clone() {
                Some(overrides) => Editor::new(&self.state).editor_style(overrides),
                None => Editor::new(&self.state),
            };

            div().size_full().child(editor)
        }
    }

    #[gpui::test]
    fn a_host_palette_wins_where_it_is_set(cx: &mut TestAppContext) {
        let host_background: Hsla = gpui::rgb(0x0a0e14).into();
        let host_foreground: Hsla = gpui::rgb(0x00d9ff).into();
        let style = rendered_editor_style(
            cx,
            Some(EditorStyleOverrides {
                background: Some(host_background),
                foreground: Some(host_foreground),
                ..Default::default()
            }),
        );
        let theme_border = cx.read(|cx| cx.theme().border);

        assert_eq!(style.background, host_background);
        assert_eq!(style.foreground, host_foreground);
        // Fields the host left alone keep the theme's values, which is what
        // makes a palette override additive rather than a takeover.
        assert_eq!(style.border, theme_border);
    }

    #[gpui::test]
    fn without_a_host_palette_the_editor_follows_the_theme(cx: &mut TestAppContext) {
        let style = rendered_editor_style(cx, None);
        let (background, foreground, gutter) = cx.read(|cx| {
            let theme = cx.theme();
            (
                theme.editor_background(),
                theme.foreground,
                theme.highlight_theme.style.editor_gutter_background,
            )
        });

        assert_eq!(style.background, background);
        assert_eq!(style.foreground, foreground);
        assert_eq!(style.editor_gutter_background, gutter);
    }

    /// Repro: 走完整 `Editor` -> `Input` frame 渲染路径的真实拖选
    /// （不预聚焦，第一击依赖 GPUI click-to-focus）。
    #[gpui::test]
    fn diag_editor_frame_click_then_drag_selects(cx: &mut TestAppContext) {
        use gpui::{Focusable as _, MouseButton, point};

        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor =
                cx.new(|cx| EditorState::new(window, cx).default_value("hello world second"));
            state = Some(editor.clone());
            OverridesHarness {
                state: editor,
                overrides: None,
            }
        });
        let state = state.unwrap();
        cx.run_until_parked();

        let (start, end) = cx.update(|_, cx| {
            let s = state.read(cx);
            let start_bounds = s.range_to_bounds(&(1..2)).unwrap();
            let end_bounds = s.range_to_bounds(&(10..11)).unwrap();
            let mid = |b: gpui::Bounds<Pixels>| point(b.origin.x, b.origin.y + b.size.height * 0.5);
            (mid(start_bounds), mid(end_bounds))
        });

        cx.update(|window, cx| {
            assert!(
                !state.read(cx).focus_handle(cx).is_focused(window),
                "precondition: editor must start unfocused"
            );
        });

        cx.simulate_mouse_down(start, MouseButton::Left, gpui::Modifiers::default());
        cx.update(|window, cx| {
            assert!(
                state.read(cx).focus_handle(cx).is_focused(window),
                "mouse down must focus the editor"
            );
        });
        cx.simulate_mouse_move(end, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, gpui::Modifiers::default());
        cx.update(|_, cx| {
            let range = state.read(cx).selected_range();
            assert_eq!(range, 1..10, "drag must select through the Input frame");
        });
    }

    /// Repro: 只读 `Editor`（审阅面板并排 diff 用的形态）的拖选。
    #[gpui::test]
    fn diag_readonly_editor_drag_selects(cx: &mut TestAppContext) {
        use gpui::{Focusable as _, MouseButton, point};

        struct ReadonlyHarness {
            state: Entity<EditorState>,
        }

        impl Render for ReadonlyHarness {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(Editor::new(&self.state).readonly(true))
            }
        }

        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor =
                cx.new(|cx| EditorState::new(window, cx).default_value("hello world second"));
            state = Some(editor.clone());
            ReadonlyHarness { state: editor }
        });
        let state = state.unwrap();
        cx.run_until_parked();

        let (start, end) = cx.update(|_, cx| {
            let s = state.read(cx);
            let start_bounds = s.range_to_bounds(&(1..2)).unwrap();
            let end_bounds = s.range_to_bounds(&(10..11)).unwrap();
            let mid = |b: gpui::Bounds<Pixels>| point(b.origin.x, b.origin.y + b.size.height * 0.5);
            (mid(start_bounds), mid(end_bounds))
        });

        cx.simulate_mouse_down(start, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, gpui::Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, gpui::Modifiers::default());
        cx.update(|window, cx| {
            let s = state.read(cx);
            let focused = s.focus_handle(cx).is_focused(window);
            let range = s.selected_range();
            assert!(
                focused,
                "readonly editor must focus on press (focus={focused}, range={range:?})"
            );
            assert_eq!(
                range,
                1..10,
                "readonly editor must still select on drag (focus={focused})"
            );
        });
    }

    #[test]
    fn an_overlay_touches_only_the_fields_it_sets() {
        let mut painted = InputEditorStyle {
            foreground: gpui::rgb(0x111111).into(),
            muted_foreground: gpui::rgb(0x222222).into(),
            background: gpui::rgb(0x333333).into(),
            border: gpui::rgb(0x444444).into(),
            selection: gpui::rgb(0x555555).into(),
            caret: gpui::rgb(0x666666).into(),
            editor_active_line: Some(gpui::rgb(0x777777).into()),
            editor_gutter_background: Some(gpui::rgb(0x888888).into()),
            editor_invisible: Some(gpui::rgb(0x999999).into()),
            fold_icon_renderer: Some(Rc::new(|_, _| div().into_any_element())),
            ..InputEditorStyle::default()
        };
        let before = painted.clone();

        let host_background: Hsla = gpui::rgb(0x0a0e14).into();
        EditorStyleOverrides {
            background: Some(host_background),
            ..Default::default()
        }
        .apply_to(&mut painted);

        assert_eq!(painted.background, host_background);
        assert_eq!(painted.foreground, before.foreground);
        assert_eq!(painted.muted_foreground, before.muted_foreground);
        assert_eq!(painted.border, before.border);
        assert_eq!(painted.selection, before.selection);
        assert_eq!(painted.caret, before.caret);
        // Moving the surface says nothing about the gutter or the active line:
        // a host that repaints one must repaint the others, which is the seam
        // this whole path exists to keep consistent.
        assert_eq!(painted.editor_active_line, before.editor_active_line);
        assert_eq!(
            painted.editor_gutter_background,
            before.editor_gutter_background
        );
        assert_eq!(painted.editor_invisible, before.editor_invisible);
        // The component's own parts survive a host palette untouched.
        let (painted_fold, before_fold) = (
            painted.fold_icon_renderer.as_ref(),
            before.fold_icon_renderer.as_ref(),
        );
        assert!(matches!((painted_fold, before_fold), (Some(a), Some(b)) if Rc::ptr_eq(a, b)));
    }

    #[test]
    fn a_host_highlight_theme_replaces_the_theme_one() {
        let host_theme = HighlightTheme::default_dark();
        let mut painted = InputEditorStyle::default();
        EditorStyleOverrides {
            highlight_styles: Some(host_theme.clone()),
            ..Default::default()
        }
        .apply_to(&mut painted);

        let expected: SharedHighlightStyleResolver = host_theme;
        assert!(Arc::ptr_eq(&painted.highlight_styles, &expected));
    }

    #[gpui::test]
    fn test_editor_gutter_style_builder(cx: &mut TestAppContext) {
        cx.update(crate::init);
        cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx));
            let defaults = GutterStyle::default()
                .with_gap(px(12.))
                .with_line_number_color(gpui::rgb(0x808080).into())
                .with_active_line_number_color(gpui::rgb(0xeeeeee).into())
                .with_line_number_font_family("Number Font")
                .with_line_number_font_size(px(12.));
            let editor = Editor::new(&state)
                .gutter_style(defaults.clone())
                .gutter_style(GutterStyle::default().with_gap(px(0.)));
            assert_eq!(editor.gutter_style, defaults.with_gap(px(0.)));
            Harness {
                state,
                text_size: None,
            }
        });
    }

    struct GutterHarness {
        state: Entity<EditorState>,
        overrides: Option<GutterStyle>,
    }

    impl Render for GutterHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Editor::new(&self.state)
                    .font_family(".SystemUIFont")
                    .text_size(rems(1.))
                    .when_some(self.overrides.clone(), |this, style| {
                        this.gutter_style(style)
                    }),
            )
        }
    }

    #[gpui::test]
    fn gutter_overrides_and_removal_reach_the_rendered_editor(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|window, cx| GutterHarness {
            state: cx.new(|cx| EditorState::new(window, cx).default_value("hello\nworld")),
            overrides: None,
        });
        let state = view.read_with(cx, |view, _| view.state.clone());
        let measure = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let state = state.read(cx);
                let caret = state
                    .prepaint_caret_geometry()
                    .expect("editor must prepaint");
                (
                    caret.cursor_bounds().left() - caret.input_bounds().left(),
                    caret.line_height(),
                    state.range_to_bounds(&(0..1)).unwrap().size.width,
                )
            })
        };
        let baseline = measure(cx);

        view.update(cx, |view, cx| {
            view.overrides = Some(
                GutterStyle::default()
                    .with_gap(px(18.))
                    .with_line_number_font_family(".SystemUIFont")
                    .with_line_number_font_size(px(16.)),
            );
            cx.notify();
        });
        let configured = measure(cx);
        assert_eq!(configured.0 - baseline.0, px(12.));
        assert_eq!((configured.1, configured.2), (baseline.1, baseline.2));

        view.update(cx, |view, cx| {
            view.overrides = Some(GutterStyle::default().with_gap(px(0.)));
            cx.notify();
        });
        let overridden = measure(cx);
        assert_eq!(configured.0 - overridden.0, px(18.));

        view.update(cx, |view, cx| {
            view.overrides = Some(
                GutterStyle::default()
                    .with_gap(px(0.))
                    .with_line_number_font_size(px(24.)),
            );
            cx.notify();
        });
        let changed = measure(cx);
        // Gutter typography must remain independent of the body metrics.
        assert!(changed.0 > overridden.0);
        assert_eq!((changed.1, changed.2), (baseline.1, baseline.2));

        view.update(cx, |view, cx| {
            view.overrides = Some(
                GutterStyle::default()
                    .with_gap(px(24.))
                    .with_line_number_font_size(px(24.)),
            );
            cx.notify();
        });
        let restored = measure(cx);
        assert_eq!(restored.0 - changed.0, px(24.));

        view.update(cx, |view, cx| {
            view.overrides = None;
            cx.notify();
        });
        assert_eq!(measure(cx), baseline);
    }

    struct Harness {
        state: Entity<EditorState>,
        /// A text size set on the editor, as `.text_sm()` would.
        text_size: Option<Pixels>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                Editor::new(&self.state)
                    .when_some(self.text_size, |this, size| this.text_size(size)),
            )
        }
    }

    #[gpui::test]
    fn gutter_and_body_follow_window_zoom_without_compounding(cx: &mut TestAppContext) {
        use crate::{ElementExt as _, Root, Theme, init};
        use std::cell::Cell;

        struct ZoomHarness {
            editor: Entity<GutterHarness>,
            spacing_edges: Rc<Cell<(Pixels, Pixels)>>,
        }

        impl Render for ZoomHarness {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let first = self.spacing_edges.clone();
                let second = self.spacing_edges.clone();
                div()
                    .relative()
                    .size_full()
                    .child(self.editor.clone())
                    .child(
                        div()
                            .absolute()
                            .flex()
                            .gap_2()
                            .child(div().w(px(1.)).h(px(1.)).on_prepaint(move |bounds, _, _| {
                                first.set((bounds.right(), first.get().1));
                            }))
                            .child(div().w(px(1.)).h(px(1.)).on_prepaint(move |bounds, _, _| {
                                second.set((second.get().0, bounds.left()));
                            })),
                    )
            }
        }

        cx.update(|cx| {
            init(cx);
            Theme::update(cx, |theme| theme.font_size = px(22.));
        });
        let spacing_edges = Rc::new(Cell::new((px(0.), px(0.))));
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| GutterHarness {
                state: cx.new(|cx| {
                    EditorState::new(window, cx)
                        .folding(false)
                        .default_value("hello\nworld")
                }),
                overrides: Some(
                    GutterStyle::default()
                        .with_gap(rems(0.75))
                        .with_line_number_font_size(rems(0.75)),
                ),
            });
            view = Some(editor.clone());
            let content = cx.new(|_| ZoomHarness {
                editor,
                spacing_edges: spacing_edges.clone(),
            });
            // Mount the production root to exercise Kit's theme-driven rem scale.
            Root::new(content, window, cx)
        });
        let view = view.unwrap();
        let state = view.read_with(cx, |view, _| view.state.clone());
        let measure = |cx: &mut VisualTestContext, rem_size: Option<f32>| {
            cx.update(|window, cx| {
                if let Some(rem_size) = rem_size {
                    Theme::update(cx, |theme| theme.font_size = px(rem_size));
                }
                // Verify that window zoom survives independently rendered frames.
                for _ in 0..2 {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }
                let caret = state.read(cx).prepaint_caret_geometry().unwrap();
                let (first_right, second_left) = spacing_edges.get();
                (
                    caret.cursor_bounds().left() - caret.input_bounds().left(),
                    caret.line_height(),
                    second_left - first_right,
                    window.rem_size(),
                )
            })
        };
        let initial = measure(cx, None);
        assert_eq!(
            (initial.1, initial.2, initial.3),
            (px(33.), px(11.), px(22.))
        );
        let baseline = measure(cx, Some(16.));
        for (rem_size, scale, expected_height) in [
            (12., 0.75, 18.),
            (24., 1.5, 36.),
            (32., 2., 48.),
            (16., 1., 24.),
        ] {
            let measured = measure(cx, Some(rem_size));
            let expected_width = baseline.0 * scale;
            // Shaping and gutter-coordinate subtraction round independently in
            // f32; allow arithmetic roundoff rather than a visible pixel offset.
            let tolerance = measured.0.abs().max(expected_width.abs()) * (4. * f32::EPSILON);
            assert!((measured.0 - expected_width).abs() <= tolerance);
            assert_eq!(measured.1, px(expected_height));
            assert_eq!(measured.2, px(rem_size * 0.5));
            assert_eq!(measured.3, px(rem_size));
        }
        assert_eq!(measure(cx, Some(16.)), baseline);
        assert_eq!(measure(cx, None), baseline);
        let zoomed = measure(cx, Some(24.));
        assert_eq!(measure(cx, None), zoomed);
        view.read_with(cx, |view, _| {
            let style = view.overrides.as_ref().unwrap();
            assert_eq!(style.gap(), Some(rems(0.75).into()));
            assert_eq!(style.line_number_font_size(), Some(rems(0.75).into()));
        });
    }

    /// The row height the editor laid out with, which follows its font size.
    fn line_height(cx: &mut TestAppContext, text_size: Option<Pixels>) -> Pixels {
        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value("fn main() {}"));
            state = Some(editor.clone());
            Harness {
                state: editor,
                text_size,
            }
        });
        let state = state.unwrap();
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));

        cx.read(|cx| {
            state
                .read(cx)
                .line_height()
                .expect("the editor must lay out")
        })
    }

    #[gpui::test]
    fn the_rows_follow_the_font_size(cx: &mut TestAppContext) {
        // With nothing set, the theme's monospace size, not the ambient one.
        assert_eq!(line_height(cx, None), px(20.));
        // A text style set on the editor refines over that, rows and all.
        assert_eq!(line_height(cx, Some(px(24.))), px(36.));
        assert_eq!(line_height(cx, Some(px(40.))), px(60.));
    }

    struct SizedHarness {
        state: Entity<EditorState>,
        /// A size set on the editor; `None` leaves the default.
        size: Option<Size>,
    }

    impl Render for SizedHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().debug_selector(|| "frame".into()).size_full().child(
                Editor::new(&self.state).when_some(self.size, |this, size| this.with_size(size)),
            )
        }
    }

    /// How far the text starts below the top of the editor's frame, and the
    /// row height it laid out with.
    fn top_inset(cx: &mut TestAppContext, size: Option<Size>) -> (Pixels, Pixels) {
        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value("fn main() {}"));
            state = Some(editor.clone());
            SizedHarness {
                state: editor,
                size,
            }
        });
        let state = state.unwrap();
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));

        let frame = cx.debug_bounds("frame").expect("the frame must lay out");
        let (text, line_height) = cx.read(|cx| {
            let state = state.read(cx);
            let line_height = state.line_height().expect("the editor must lay out");
            (state.input_bounds(), line_height)
        });
        (text.top() - frame.top(), line_height)
    }

    #[gpui::test]
    fn the_insets_follow_the_size(cx: &mut TestAppContext) {
        let (medium, rows) = top_inset(cx, Some(Size::Medium));
        // With no size set, the editor keeps the medium insets it always had.
        assert_eq!(top_inset(cx, None), (medium, rows));
        for size in [Size::XSmall, Size::Small, Size::Large] {
            let (inset, line_height) = top_inset(cx, Some(size));
            assert_eq!(
                medium - inset,
                Size::Medium.input_py() - size.input_py(),
                "{size:?}"
            );
            // Only the insets change, not the font.
            assert_eq!(line_height, rows, "{size:?}");
        }
    }

    #[gpui::test]
    fn a_gutter_on_the_right_keeps_the_padding_it_has_on_the_left(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value("fn main() {}"));
            state = Some(editor.clone());
            Harness {
                state: editor,
                text_size: None,
            }
        });
        let state = state.unwrap();
        let mut padding = |side: crate::Side| {
            VisualTestContext::update(cx, |window, cx| {
                state.update(cx, |state, cx| state.set_gutter_side(side, cx));
                window.draw(cx).clear(cx);
                let bounds = state.read(cx).input_bounds();
                (bounds.left(), window.viewport_size().width - bounds.right())
            })
        };

        let (left_outer, left_inner) = padding(crate::Side::Left);
        let (right_inner, right_outer) = padding(crate::Side::Right);
        assert!(left_outer < left_inner);
        assert_eq!(right_outer, left_outer);
        assert_eq!(right_inner, left_inner);
    }

    #[gpui::test]
    fn language_config_works_without_render_sync(cx: &mut TestAppContext) {
        use crate::input::{AutoClosingPair, language_config::LanguageConfig, set_language_config};
        use gpui::EntityInputHandler as _;
        cx.update(crate::init);
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("plaintext"));
            // Plain-text defaults apply before the first render.
            editor.update(cx, |state, cx| {
                state.replace_text_in_range(None, "(", window, cx);
                assert_eq!(state.text().to_string(), "(");
                state.set_value("", window, cx);
                state.set_highlighter("json", cx);
                state.replace_text_in_range(None, "[", window, cx);
                assert_eq!(state.text().to_string(), "[]");
            });
            state = Some(editor.clone());
            Harness {
                state: editor,
                text_size: None,
            }
        });
        let state = state.unwrap();
        VisualTestContext::update(cx, |_, cx| {
            set_language_config(
                "json",
                LanguageConfig::default().auto_closing_pairs([AutoClosingPair::new("«", "»")]),
                cx,
            );
        });
        // A styled render must preserve the registered configuration.
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));
        VisualTestContext::update(cx, |window, cx| {
            state.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.replace_text_in_range(None, "«", window, cx);
                assert_eq!(state.text().to_string(), "«»");
                state.set_value("if enabled:", window, cx);
                state.set_selected_range(11..11, cx);
                state.set_highlighter("python", cx);
                state.focus(window, cx);
            });
        });
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));
        cx.simulate_keystrokes("enter");
        cx.read(|cx| assert_eq!(state.read(cx).text().to_string(), "if enabled:\n  "));
    }

    #[gpui::test]
    fn aliases_share_config_even_when_registered_before_init(cx: &mut TestAppContext) {
        use crate::input::{AutoClosingPair, language_config::LanguageConfig, set_language_config};
        use gpui::EntityInputHandler as _;
        cx.update(|cx| {
            set_language_config(
                "py",
                LanguageConfig::default().auto_closing_pairs([AutoClosingPair::new("«", "»")]),
                cx,
            )
        });
        cx.update(crate::init);
        cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("PYTHON"));
            editor.update(cx, |state, cx| {
                state.replace_text_in_range(None, "«", window, cx);
                assert_eq!(state.text().to_string(), "«»");
            });
            set_language_config("pyi", LanguageConfig::default().auto_closing_pairs([]), cx);
            editor.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.set_highlighter("py", cx);
                state.replace_text_in_range(None, "(", window, cx);
                assert_eq!(state.text().to_string(), "(");
            });
            Harness {
                state: editor,
                text_size: None,
            }
        });
    }

    #[cfg(all(feature = "tree-sitter-python", feature = "tree-sitter-rust"))]
    #[gpui::test]
    fn syntax_follows_language_before_first_render_and_after_switch(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler as _;
        cx.update(crate::init);
        cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("python")
                    .default_value("\"hello world\"")
            });
            editor.update(cx, |state, cx| {
                state.set_selected_range(6..6, cx);
                state.replace_text_in_range(None, "(", window, cx);
                assert_eq!(state.text().to_string(), "\"hello( world\"");
                state.set_value("# comment ", window, cx);
                state.set_selected_range(10..10, cx);
                state.replace_text_in_range(None, "(", window, cx);
                assert_eq!(state.text().to_string(), "# comment (");
                state.set_value("# comment ", window, cx);
                state.set_selected_range(10..10, cx);
                state.set_highlighter("rust", cx);
                state.replace_text_in_range(None, "(", window, cx);
                assert_eq!(state.text().to_string(), "# comment ()");
            });
            Harness {
                state: editor,
                text_size: None,
            }
        });
    }

    #[cfg(feature = "tree-sitter-python")]
    #[gpui::test]
    fn python_pairing_uses_pre_edit_context(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler as _;
        cx.update(crate::init);
        for (before, cursor, typed, expected) in [
            ("x = ", 4, "\"", "x = \"\""),
            ("x = f\"{value}\"", 12, "(", "x = f\"{value()}\""),
            ("x = \"value\"", 7, "(", "x = \"va(lue\""),
            ("x = \"value\"", 5, "(", "x = \"(value\""),
            ("x = \"value\"", 10, "(", "x = \"value(\""),
        ] {
            let mut state = None;
            let (_, cx) = cx.add_window_view(|window, cx| {
                let editor = cx.new(|cx| EditorState::new(window, cx).default_value(before));
                state = Some(editor.clone());
                Harness {
                    state: editor,
                    text_size: None,
                }
            });
            let state = state.unwrap();
            VisualTestContext::update(cx, |window, cx| {
                state.update(cx, |state, cx| {
                    state.set_highlighter("python", cx);
                    state.set_selected_range(cursor..cursor, cx);
                    state.replace_text_in_range(None, typed, window, cx);
                    assert_eq!(state.text().to_string(), expected);
                });
            });
        }
    }
    #[cfg(feature = "tree-sitter-rust")]
    #[gpui::test]
    fn generated_comment_closer_survives_syntax_changes(cx: &mut TestAppContext) {
        use crate::input::{AutoClosingPair, SyntaxContext, language_config::LanguageConfig};
        use gpui::EntityInputHandler as _;
        cx.update(crate::init);
        cx.update(|cx| {
            crate::input::set_language_config(
                "rust",
                LanguageConfig::default().auto_closing_pairs([AutoClosingPair::new("/*", "*/")
                    .not_in([SyntaxContext::String, SyntaxContext::Comment])]),
                cx,
            )
        });
        let mut state = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).language("rust"));
            state = Some(editor.clone());
            Harness {
                state: editor,
                text_size: None,
            }
        });
        let state = state.unwrap();
        VisualTestContext::update(cx, |window, cx| {
            state.update(cx, |state, cx| {
                state.set_highlighter("rust", cx);

                for text in ["/", "*", "x", "*", "/"] {
                    state.replace_text_in_range(None, text, window, cx);
                }
                assert_eq!(state.text().to_string(), "/*x*/");
                state.replace_text_in_range(None, "!", window, cx);
                assert_eq!(state.text().to_string(), "/*x*/!");
            });
        });
    }

    #[gpui::test]
    fn row_backgrounds_alone_keep_the_gutter_width(cx: &mut TestAppContext) {
        use crate::input::{LineDecoration, LineDecorationProvider};
        use std::ops::Range;

        struct Backgrounds;

        impl LineDecorationProvider for Backgrounds {
            fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
                rows.map(|row| LineDecoration::new(row).with_background(cx.theme().success))
                    .collect()
            }
        }

        cx.update(crate::init);
        let mut editor = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx).default_value("first\nsecond"));
            editor = Some(state.clone());
            Harness {
                state,
                text_size: None,
            }
        });
        let editor = editor.unwrap();
        VisualTestContext::update(cx, |window, cx| {
            window.draw(cx).clear(cx);
            let text_x = |cx: &App| editor.read(cx).range_to_bounds(&(0..0)).unwrap().left();
            let plain = text_x(cx);
            editor.update(cx, |state, cx| {
                state.create_line_decorations_collection(Rc::new(Backgrounds), cx);
            });
            window.draw(cx).clear(cx);
            assert_eq!(text_x(cx), plain);
        });
    }

    #[gpui::test]
    fn gutter_icons_follow_editor_font_changes_without_changing_rem(cx: &mut TestAppContext) {
        use crate::IconName;
        use crate::input::{LineDecoration, LineDecorationProvider};
        use gpui_kit_assets::IconNamed as _;
        use std::ops::Range;

        struct Icons;

        impl LineDecorationProvider for Icons {
            fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
                rows.map(|row| {
                    LineDecoration::new(row)
                        .with_gutter_icon(IconName::Plus.path(), cx.theme().success)
                })
                .collect()
            }

            fn has_gutter_icons(&self) -> bool {
                true
            }
        }

        cx.update(crate::init);
        let mut editor = None;
        let mut harness = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx).default_value("first\nsecond"));
            editor = Some(state.clone());
            harness = Some(cx.entity());
            Harness {
                state,
                text_size: None,
            }
        });
        let editor = editor.unwrap();
        let harness = harness.unwrap();
        VisualTestContext::update(cx, |window, cx| {
            let rem_size = window.rem_size();
            let mut previous = None;
            for font_size in [px(11.), px(20.)] {
                harness.update(cx, |view, cx| {
                    view.text_size = Some(font_size);
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                let without = editor.read(cx).range_to_bounds(&(0..0)).unwrap().left();
                let collection = editor.update(cx, |state, cx| {
                    state.create_line_decorations_collection(Rc::new(Icons), cx)
                });
                window.draw(cx).clear(cx);
                let state = editor.read(cx);
                let column = state.range_to_bounds(&(0..0)).unwrap().left() - without;
                let row_height = state.row_bounds(0).unwrap().size.height;
                assert!(column > px(0.));
                if let Some((previous_column, previous_height)) = previous {
                    assert!(
                        column > previous_column,
                        "the icons' column did not follow the font"
                    );
                    let expected = previous_column * (row_height / previous_height);
                    assert!(
                        (column - expected).abs() < px(0.01),
                        "icons and rows scaled apart: column {column:?}, previous column {previous_column:?}, row {row_height:?}, previous row {previous_height:?}"
                    );
                }
                previous = Some((column, row_height));
                assert_eq!(window.rem_size(), rem_size);
                collection.clear(cx);
                window.draw(cx).clear(cx);
                assert_eq!(
                    editor.read(cx).range_to_bounds(&(0..0)).unwrap().left(),
                    without
                );
            }
        });
    }

    struct MenuHarness {
        state: Entity<EditorState>,
        opened: Rc<std::cell::RefCell<Vec<Vec<Option<SharedString>>>>>,
    }

    impl Render for MenuHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let state = self.state.clone();
            let opened = self.opened.clone();
            div()
                .size_full()
                .child(Editor::new(&self.state).context_menu(move |menu, _, cx| {
                    let state = state.read(cx);
                    let menu = match state.context_menu_hit() {
                        Some(InputHit {
                            area:
                                InputHitArea::Gutter {
                                    column: Some(GutterColumn::LineNumbers),
                                    ..
                                },
                            row: Some(row),
                            ..
                        }) => menu
                            .menu(format!("Line {row}"), Box::new(SelectAll))
                            .separator(),
                        _ => menu,
                    };
                    let menu = default_context_menu(menu, state.context_menu_capabilities());
                    opened.borrow_mut().push(menu.labels());
                    NativeMenu::new()
                }))
        }
    }

    #[gpui::test]
    fn a_custom_context_menu_knows_the_line_number_it_was_opened_on(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let opened: Rc<std::cell::RefCell<Vec<_>>> = Default::default();
        let mut editor = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx).default_value("one\ntwo\nthree"));
            editor = Some(state.clone());
            MenuHarness {
                state,
                opened: opened.clone(),
            }
        });
        let editor = editor.unwrap();
        VisualTestContext::update(cx, |window, cx| window.draw(cx).clear(cx));
        let (gutter, text) = cx.read(|cx| {
            let state = editor.read(cx);
            let y = state.row_bounds(1).unwrap().center().y;
            let column = |x: &Pixels| {
                matches!(
                    state.hit_test(gpui::point(*x, y)).map(|hit| hit.area),
                    Some(InputHitArea::Gutter {
                        column: Some(GutterColumn::LineNumbers),
                        ..
                    })
                )
            };
            let xs: Vec<Pixels> = (0..200).map(|x| px(x as f32)).collect();
            let gutter = *xs.iter().find(|x| column(x)).expect("a line number");
            let text = state.range_to_bounds(&(4..4)).unwrap().left() + px(2.);
            (gpui::point(gutter, y), gpui::point(text, y))
        });
        for position in [gutter, text] {
            cx.simulate_mouse_down(position, gpui::MouseButton::Right, Default::default());
            cx.simulate_mouse_up(position, gpui::MouseButton::Right, Default::default());
            cx.run_until_parked();
        }

        let defaults = default_context_menu(
            NativeMenu::new(),
            cx.read(|cx| editor.read(cx).context_menu_capabilities()),
        )
        .labels();
        assert!(defaults.contains(&Some("Copy".into())), "{defaults:?}");
        let opened = opened.borrow();
        assert_eq!(opened.len(), 2);
        let mut on_line_number = vec![Some("Line 1".into()), None];
        on_line_number.extend(defaults.iter().cloned());
        assert_eq!(opened[0], on_line_number);
        assert_eq!(opened[1], defaults);
    }

    #[gpui::test]
    fn test_on_paste_builder(cx: &mut TestAppContext) {
        use gpui::{AppContext as _, Render};

        struct PasteProbe;
        impl Render for PasteProbe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        cx.update(crate::init);
        let _ = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| EditorState::new(window, cx));
            assert!(Editor::new(&state).paste_handler.is_none());
            let editor = Editor::new(&state).on_paste(|_, _, _| true);
            assert!(editor.paste_handler.is_some());
            PasteProbe
        });
    }
}
