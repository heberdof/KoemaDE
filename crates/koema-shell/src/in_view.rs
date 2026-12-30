//! What has the keyboard stays in view in a list that scrolls, while the list changes by itself.

use std::cell::Cell;

use gtk4::{glib, graphene, prelude::*};

/// To be called before the lines under `list` change: if the one with the keyboard is in view and the
/// change takes it elsewhere, what scrolls it scrolls just enough to show it again. A line that was out
/// of view stays there: whoever scrolled away from it is not brought back.
pub fn keep_in_view(list: &impl IsA<gtk4::Widget>) {
    let list = list.upcast_ref::<gtk4::Widget>();
    let Some((page, focus)) = with_the_keyboard(list) else {
        return;
    };
    let in_view = (focus.compute_bounds(&page))
        .is_some_and(|at| at.y() >= -1.0 && at.y() + at.height() <= page.height() as f32 + 1.0);
    if !in_view {
        return;
    }
    let before = place(&page, &focus);
    // the lines have their places only once a frame was laid out with them
    let laid_out = Cell::new(false);
    list.add_tick_callback(move |list, _| {
        if !laid_out.replace(true) {
            return glib::ControlFlow::Continue;
        }
        if let Some((page, focus)) = with_the_keyboard(list)
            && place(&page, &focus) != before
        {
            page.scroll_to(&focus, None);
        }
        glib::ControlFlow::Break
    });
}

/// What has the keyboard under `list`, and what scrolls it.
fn with_the_keyboard(list: &gtk4::Widget) -> Option<(gtk4::Viewport, gtk4::Widget)> {
    let focus = list.root()?.focus().filter(|focus| focus.is_ancestor(list))?;
    let page = focus.ancestor(gtk4::Viewport::static_type()).and_downcast()?;
    Some((page, focus))
}

/// Where `widget` is in what `page` scrolls, which a scroll does not change.
fn place(page: &gtk4::Viewport, widget: &gtk4::Widget) -> Option<graphene::Point> {
    widget.compute_point(&page.child()?, &graphene::Point::zero())
}
