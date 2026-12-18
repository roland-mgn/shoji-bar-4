//! Unified MacBook-compact Voronoi Crystal Ice context menus for `shoji-bar-4`.
//!
//! Built directly on `anti_webui::menu_with` so Wayland `xdg_popup` grabs, keyboard navigation,
//! `150ms` hover submenus, and outside-click dismissal behave natively while rendering a single
//! `10px`-rounded Crystal Ice card with `28px` rows and `1px` inset group dividers.

use crate::theme::{
    TextStyle, colors, crystal_menu_bg, crystal_menu_hover, crystal_menu_separator, frosted_border,
    glass_shadows,
};
use anti_webui::core::geometry::RectI;
use anti_webui::prelude::*;
use anti_webui_md3e::components::sized_icon;
use anti_webui_md3e::icons::{self, Symbol};
use anti_webui_md3e::motion::fast_effects;
use std::cell::Cell;
use std::rc::Rc;

type When = Rc<dyn Fn() -> bool>;

const MENU_RADIUS: f32 = 10.0;
const MENU_PADDING: f32 = 4.0;
const MENU_MIN_W: f32 = 148.0;
const MENU_MAX_W: f32 = 260.0;
const ROW_HEIGHT: f32 = 28.0;
const ROW_PAD_X: f32 = 10.0;
const ROW_RADIUS: f32 = 6.0;
const ICON_SIZE: f32 = 16.0;

/// An item inside a Crystal Ice context menu.
#[derive(Clone, Default)]
pub struct CrystalMenuItem {
    label: String,
    icon: Option<&'static Symbol>,
    trailing: Option<String>,
    selected: Option<When>,
    disabled: Option<When>,
    on_click: Option<Rc<dyn Fn()>>,
    submenu: Option<Rc<Vec<Vec<CrystalMenuItem>>>>,
}

/// Creates a Crystal Ice menu item with `label`.
pub fn crystal_item(label: impl Into<String>) -> CrystalMenuItem {
    CrystalMenuItem {
        label: label.into(),
        ..CrystalMenuItem::default()
    }
}

impl CrystalMenuItem {
    /// Sets a leading `16px` Material icon.
    pub fn icon(mut self, symbol: &'static Symbol) -> Self {
        self.icon = Some(symbol);
        self
    }

    /// Sets muted trailing text (such as a shortcut hint).
    pub fn trailing(mut self, text: impl Into<String>) -> Self {
        self.trailing = Some(text.into());
        self
    }

    /// Marks the item as toggled/checked while `f` returns true.
    pub fn selected_when(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.selected = Some(Rc::new(f));
        self
    }

    /// Disables pointer and keyboard activation while `f` returns true.
    pub fn disabled_when(mut self, f: impl Fn() -> bool + 'static) -> Self {
        self.disabled = Some(Rc::new(f));
        self
    }

    /// Runs `f` when the item is chosen.
    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// Attaches a cascading submenu opened on hover, click, or Right arrow.
    pub fn submenu(mut self, groups: Vec<Vec<CrystalMenuItem>>) -> Self {
        self.submenu = Some(Rc::new(groups));
        self
    }
}

/// Placement and modality options for [`crystal_menu`].
#[derive(Clone)]
pub struct CrystalMenuStyle {
    placement: Placement,
    anchor: Option<NodeRef>,
    gap: i32,
    modal: bool,
}

impl Default for CrystalMenuStyle {
    fn default() -> Self {
        Self {
            placement: Placement::BelowStart,
            anchor: None,
            gap: 4,
            modal: false,
        }
    }
}

impl CrystalMenuStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    #[allow(dead_code)]
    pub fn anchor(mut self, anchor: NodeRef) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub fn gap(mut self, gap: i32) -> Self {
        self.gap = gap;
        self
    }

    /// Keeps focus trapped inside the menu and restores previous focus on close.
    pub fn modal(mut self) -> Self {
        self.modal = true;
        self
    }
}

/// Renders a static set of menu groups whenever `open` becomes true.
pub fn crystal_menu(
    open: impl Fn() -> bool + 'static,
    on_dismiss: impl Fn() + 'static,
    groups: Vec<Vec<CrystalMenuItem>>,
    style: CrystalMenuStyle,
) -> Show {
    crystal_menu_fn(open, on_dismiss, move || groups.clone(), style)
}

/// Renders freshly computed menu groups each time the menu opens.
pub fn crystal_menu_fn(
    open: impl Fn() -> bool + 'static,
    on_dismiss: impl Fn() + 'static,
    groups: impl Fn() -> Vec<Vec<CrystalMenuItem>> + 'static,
    style: CrystalMenuStyle,
) -> Show {
    let mut options = MenuOptions::new()
        .placement(style.placement)
        .gap(style.gap);
    if !style.modal {
        options = options.not_modal();
    }
    if let Some(anchor) = style.anchor {
        options = options.anchor(anchor);
    }
    let groups: Rc<dyn Fn() -> Vec<Vec<CrystalMenuItem>>> = Rc::new(groups);
    menu_with(open, on_dismiss, options, move |m| {
        body(m, groups)
    })
}

/// Opens a context menu anchored at the pointer rectangle stored in `at`.
pub fn crystal_menu_at(
    at: Signal<Option<RectI>>,
    groups: impl Fn() -> Vec<Vec<CrystalMenuItem>> + 'static,
    style: CrystalMenuStyle,
) -> Show {
    let mut options = MenuOptions::new()
        .placement(style.placement)
        .gap(style.gap)
        .at(at);
    if !style.modal {
        options = options.not_modal();
    }
    if let Some(anchor) = style.anchor {
        options = options.anchor(anchor);
    }
    let groups: Rc<dyn Fn() -> Vec<Vec<CrystalMenuItem>>> = Rc::new(groups);
    menu_with(
        move || at.with(Option::is_some),
        move || at.set(None),
        options,
        move |m| body(m, groups),
    )
}

fn non_empty_groups(groups: Vec<Vec<CrystalMenuItem>>) -> Vec<Vec<CrystalMenuItem>> {
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .collect()
}

fn body(
    m: MenuState,
    groups: Rc<dyn Fn() -> Vec<Vec<CrystalMenuItem>>>,
) -> impl Fn() -> Div + 'static {
    move || {
        let active_groups = non_empty_groups(groups());
        let next = Rc::new(Cell::new(0usize));
        let mut children: Vec<View> = Vec::new();
        for (idx, group) in active_groups.into_iter().enumerate() {
            if idx > 0 {
                children.push(separator_view().into_view());
            }
            for item in group {
                let at = next.get();
                next.set(at + 1);
                children.push(item_view(m, item, at));
            }
        }
        // Render at full 1.0 opacity and scale on Frame 1 so ShojiWM's
        // `on-source-damage-box` POPUP_BLUR captures the full 0.42 Crystal Ice
        // mask immediately, even over static backdrops like the desktop wallpaper.
        div()
            .flex()
            .flex_col()
            .p(MENU_PADDING)
            .rounded(MENU_RADIUS)
            .min_w(MENU_MIN_W)
            .max_w(MENU_MAX_W)
            .border(1.0_f32)
            .shadows(glass_shadows(0.22))
            .dyn_style(move |s| s.bg(crystal_menu_bg()).border_color(frosted_border()))
            .children(children)
    }
}

fn separator_view() -> Div {
    div()
        .h(1.0)
        .mx(6.0)
        .my(4.0)
        .flex_none()
        .dyn_style(|s| s.bg(crystal_menu_separator()))
}

fn is_row_highlighted(disabled: bool, is_lit: bool, has_submenu: bool, is_open: bool) -> bool {
    !disabled && (is_lit || (has_submenu && is_open))
}

fn item_view(m: MenuState, item: CrystalMenuItem, at: usize) -> View {
    let CrystalMenuItem {
        label,
        icon,
        trailing,
        selected,
        disabled,
        on_click,
        submenu,
    } = item;

    let is_disabled_opt = disabled.clone();
    let is_disabled: When = disabled.unwrap_or_else(|| Rc::new(|| false));
    let is_selected: Option<When> = selected;
    let has_submenu = submenu.is_some();

    let off_for_bg = is_disabled.clone();
    let highlighted = memo(move || {
        is_row_highlighted(off_for_bg(), m.is_lit(at), has_submenu, m.is_open(at))
    });
    let hover_bg = follow(
        move || {
            let base = crystal_menu_hover();
            if highlighted.get() {
                base
            } else {
                base.with_alpha(0.0)
            }
        },
        fast_effects(),
    );

    let off_for_fg = is_disabled.clone();
    let fg_color = move || {
        let c = colors();
        if off_for_fg() {
            c.on_surface.with_alpha(0.38)
        } else {
            c.on_surface
        }
    };
    let off_for_muted = is_disabled.clone();
    let muted_color = move || {
        let c = colors();
        if off_for_muted() {
            c.on_surface.with_alpha(0.38)
        } else {
            c.on_surface_variant
        }
    };

    let lead: Option<Div> = match icon {
        Some(symbol) => {
            let fg = muted_color.clone();
            Some(
                sized_icon(symbol, ICON_SIZE)
                    .flex_none()
                    .dyn_style(move |s| s.text_color(fg())),
            )
        }
        None => is_selected.as_ref().map(|sel| {
            let sel = sel.clone();
            let fg = fg_color.clone();
            div()
                .flex_none()
                .size(ICON_SIZE)
                .flex()
                .items_center()
                .justify_center()
                .dyn_style(move |s| {
                    s.opacity(if sel() { 1.0 } else { 0.0_f32 })
                        .text_color(fg())
                })
                .child(sized_icon(icons::CHECK, ICON_SIZE))
        }),
    };

    let trailing_node = trailing.map(|keys| {
        let muted = muted_color.clone();
        TextStyle::LABEL_MEDIUM
            .apply(div())
            .ml(12.0)
            .flex_none()
            .dyn_style(move |s| s.text_color(muted()))
            .child(text(keys))
    });

    let submenu_arrow = has_submenu.then(|| {
        let muted = muted_color.clone();
        sized_icon(icons::CHEVRON_RIGHT, ICON_SIZE)
            .ml(8.0)
            .flex_none()
            .dyn_style(move |s| s.text_color(muted()))
    });

    let off_for_cursor = is_disabled.clone();
    let off_for_focus = is_disabled.clone();
    let fg_for_label = fg_color.clone();
    let node = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(8.0_f32)
        .min_h(ROW_HEIGHT)
        .px(ROW_PAD_X)
        .rounded(ROW_RADIUS)
        .border(1.0_f32)
        .select_none()
        .dyn_style(move |s| {
            let keyed = !off_for_focus() && m.is_lit(at) && m.keyed();
            s.bg(hover_bg.get())
                .border_color(if keyed {
                    colors().primary.with_alpha(0.65)
                } else {
                    Color::TRANSPARENT
                })
                .text_color(fg_for_label())
                .cursor(if off_for_cursor() {
                    CursorIcon::Default
                } else {
                    CursorIcon::Pointer
                })
        })
        .children(lead)
        .child(
            div()
                .flex_1()
                .min_w(0.0)
                .overflow_hidden()
                .child(TextStyle::COMPACT_LABEL.apply(div().whitespace_nowrap().child(text(label)))),
        )
        .children(trailing_node)
        .children(submenu_arrow);

    match submenu {
        Some(groups) => {
            let sub_groups: Rc<dyn Fn() -> Vec<Vec<CrystalMenuItem>>> =
                Rc::new(move || (*groups).clone());
            m.submenu(at, node, move |child| body(child, sub_groups))
                .into_view()
        }
        None => {
            let mut choice = MenuChoice::new(move || {
                if let Some(run) = &on_click {
                    run();
                }
            });
            if let Some(off) = is_disabled_opt {
                choice = choice.disabled_when(move || off());
            }
            m.item(at, node, choice).into_view()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_groups_are_stripped_before_separator_insertion() {
        let filtered = non_empty_groups(vec![
            vec![],
            vec![crystal_item("One")],
            vec![],
            vec![crystal_item("Two"), crystal_item("Three")],
            vec![],
        ]);
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].len(), 1);
        assert_eq!(filtered[1].len(), 2);
        assert_eq!(filtered.len().saturating_sub(1), 1);
    }

    #[test]
    fn all_empty_groups_yield_no_groups_or_separators() {
        let filtered = non_empty_groups(vec![vec![], vec![]]);
        assert!(filtered.is_empty());
        assert_eq!(filtered.len().saturating_sub(1), 0);
    }

    #[test]
    fn normal_row_ignores_stale_sub_open_highlight() {
        assert!(!is_row_highlighted(false, false, false, true));
        assert!(is_row_highlighted(false, true, false, false));
    }

    #[test]
    fn submenu_row_stays_highlighted_while_open_and_disabled_never_lights() {
        assert!(is_row_highlighted(false, false, true, true));
        assert!(!is_row_highlighted(true, true, true, true));
    }
}
