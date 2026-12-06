//! 让邮件自己的富文本布局参与 GPUI 窗口选区。
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, Pixels, SharedString, Subscription, TextLayout, Window,
    base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun},
    fill, point,
};
use std::ops::Range;

pub(super) struct SelectableRun {
    pub child: AnyElement,
    pub order: u64,
    pub text: SharedString,
    pub layout: TextLayout,
    pub selection_color: Hsla,
    pub selection_focus: Option<gpui_kit::FocusHandle>,
    pub all: bool,
}

pub(super) struct Selection {
    handle: TextSelectionHandle,
    _refresh: Subscription,
}

impl Element for SelectableRun {
    type RequestLayoutState = TextSelectionHandle;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::NamedInteger("reader-text".into(), self.order))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, TextSelectionHandle) {
        let selection = window.with_element_state(
            id.expect("reader text has a document position"),
            |prior: Option<Selection>, window| {
                let selection = prior.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new("", cx);
                    let refresh = handle.refresh_window_on_change(window, cx);
                    Selection {
                        handle,
                        _refresh: refresh,
                    }
                });
                (selection.handle.clone(), selection)
            },
        );
        (self.child.request_layout(window, cx), selection)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut TextSelectionHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
        let text_bounds = self.layout.bounds();
        #[cfg(feature = "ui-harness")]
        if self.order <= 3 {
            crate::harness::record_polish_target(
                format!("reader-text-{}", self.order),
                text_bounds,
            );
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        handle.register(
            TextSelectionRegistration::new(hitbox, bounds)
                .with_document_order(self.order)
                .with_text_bounds(vec![text_bounds])
                .with_rendered_element(handle, window, cx),
            window,
            cx,
        );
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut TextSelectionHandle,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let projection = handle.update_runs(
            &[
                TextSelectionRun::new(self.text.clone(), self.layout.clone(), bounds)
                    .with_document_order(self.order),
            ],
            cx,
        );
        if self.all {
            self.highlight(0..self.text.len(), window);
        } else {
            for range in projection.ranges().iter().flatten() {
                self.highlight(range.clone(), window);
            }
        }
        self.child.paint(window, cx);
    }
}

impl SelectableRun {
    fn highlight(&self, range: Range<usize>, window: &mut Window) {
        let (Some(start), Some(end)) = (
            self.layout.position_for_index(range.start),
            self.layout.position_for_index(range.end),
        ) else {
            return;
        };
        let line = self.layout.line_height();
        let bounds = self.layout.bounds();
        let mut color = self.selection_color;
        if self
            .selection_focus
            .as_ref()
            .is_some_and(|focus| !focus.is_focused(window))
        {
            color.a *= 0.34;
        }
        let mut paint = |left, top, right, bottom| {
            if right > left && bottom > top {
                window.paint_quad(fill(
                    Bounds::from_corners(point(left, top), point(right, bottom)),
                    color,
                ));
            }
        };
        if start.y == end.y {
            paint(
                start.x.min(end.x),
                start.y,
                start.x.max(end.x),
                start.y + line,
            );
        } else {
            paint(start.x, start.y, bounds.right(), start.y + line);
            paint(bounds.left(), start.y + line, bounds.right(), end.y);
            paint(bounds.left(), end.y, end.x, end.y + line);
        }
    }
}
