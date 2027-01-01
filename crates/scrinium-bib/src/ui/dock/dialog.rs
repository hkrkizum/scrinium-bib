//! Long-lived editors normally open in a main-window dialog. Keep their
//! ownership and the original window when promoting and restoring them.
use super::*;
use gpui_kit::component::Disableable as _;

pub(crate) trait Editor: Render + Sized {
    const TITLE: &'static str;
    const WIDTH: f32;
    fn present(view: Entity<Self>, window: &mut Window, cx: &mut App);
    fn locked(&self, cx: &App) -> bool;
}

pub(crate) fn resume<T: Editor>(cx: &mut App) -> bool {
    let Some(desk) = workspace(cx) else {
        return false;
    };
    let Some(id) = desk
        .read(cx)
        .items
        .iter()
        .find(|p| p.restore.is_some() && p.view.clone().downcast::<T>().is_ok())
        .map(|p| p.view.entity_id())
    else {
        return false;
    };
    activate(id, cx)
}

pub(crate) fn close<T: Editor>(window: &mut Window, cx: &mut Context<T>) {
    if pinned(cx) {
        finish(cx.entity_id(), window, cx);
    } else {
        window.close_dialog(cx);
    }
}

fn pinned<T: Editor>(cx: &Context<T>) -> bool {
    workspace(cx).is_some_and(|desk| desk.read(cx).index(cx.entity_id()).is_some())
}

pub(crate) fn pin<T: Editor>(this: &T, cx: &Context<T>) -> Option<Button> {
    if pinned(cx) {
        return None;
    }
    Some(
        Button::new("dock-dialog")
            .small()
            .ghost()
            .label(label("dock-pin"))
            .disabled(this.locked(cx))
            .on_click(cx.listener(|this, _, w, cx| {
                if this.locked(cx) {
                    return;
                }
                let Some(desk) = workspace(cx) else {
                    return;
                };
                let view = cx.entity();
                let check = cx.weak_entity();
                let restore = view.clone();
                let panel = Panel {
                    view: view.into(),
                    title: label(T::TITLE).into(),
                    minimum: size(px(T::WIDTH), px(560.)),
                    fixed_form: true,
                    guard: Some(Rc::new(move |_, cx| {
                        check.upgrade().is_none_or(|v| !v.read(cx).locked(cx))
                    })),
                    restore: Some(Rc::new(move |w, cx| T::present(restore.clone(), w, cx))),
                };
                w.close_dialog(cx);
                desk.update(cx, |desk, cx| {
                    let i = desk.items.len();
                    desk.items.push(panel);
                    desk.pin(i, cx);
                });
            })),
    )
}

pub(crate) fn escape<T: Editor>(view: &Entity<T>, window: &Window, cx: &mut App) {
    view.update(cx, |_, cx| {
        crate::widgets::dismiss::on_escape(window, cx, |this, w, cx| {
            if pinned(cx) && !this.locked(cx) {
                close(w, cx);
            }
        })
    });
}
