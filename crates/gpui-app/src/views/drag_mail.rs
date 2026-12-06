//! 三栏间拖放与本地导航排序。
use super::{
    drag_rules::{Denial, drop_verdict},
    operations::Operation,
    reader::MailSelection,
    shell::Shell,
    tr,
};
use gpui_kit::{
    AppContext as _, Bounds, Context, Div, InteractiveElement as _, ParentElement as _, Pixels,
    Point, Render, Stateful, StatefulInteractiveElement as _, Styled as _, Window, anchored, div,
    point, prelude::FluentBuilder as _, px, rgb,
};
use mailbox_service::{
    dtos::{AccountDto, FolderDto, FolderMoveRequestDto},
    folder::folder_move,
};

#[derive(Clone)]
pub(super) enum MailDrag {
    Account(String),
    Folder(String),
    Messages(Vec<MailSelection>),
}

#[derive(Clone, Copy)]
pub(super) struct DragHover {
    pointer: Point<Pixels>,
    pub(super) reason: Option<&'static str>,
}

struct DragBadge {
    label: String,
    theme: crate::theme::MailboxTheme,
}

impl Render for DragBadge {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        let cursor = window.mouse_position();
        let y = if cursor.y + px(55.) < window.viewport_size().height {
            px(22.)
        } else {
            px(-49.)
        };
        let position = cursor + point(px(15.), y);
        anchored()
            .position(position)
            .snap_to_window_with_margin(px(8.))
            .child(
                div()
                    .max_w(px(240.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(self.theme.border))
                    .shadow_md()
                    .bg(rgb(self.theme.surface_raised))
                    .text_color(rgb(self.theme.foreground))
                    .child(div().truncate().child(self.label.clone()))
                    .when(cfg!(feature = "ui-harness"), |badge| {
                        badge.child(
                            gpui_kit::canvas(
                                |_, _, _| (),
                                |bounds, (), _, _| {
                                    #[cfg(feature = "ui-harness")]
                                    crate::harness::record_polish_target(
                                        "drag-badge".to_owned(),
                                        bounds,
                                    );
                                    #[cfg(not(feature = "ui-harness"))]
                                    let _ = bounds;
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                    }),
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropZone {
    Inside,
    Before,
    After,
}

const FOLDER_EDGE: f32 = 7.;

fn folder_zone(bounds: Bounds<Pixels>, pointer: Point<Pixels>) -> DropZone {
    if pointer.y < bounds.top() + px(FOLDER_EDGE) {
        DropZone::Before
    } else if pointer.y >= bounds.bottom() - px(FOLDER_EDGE) {
        DropZone::After
    } else {
        DropZone::Inside
    }
}

impl Shell {
    pub(super) fn active_drag_reason(&self, window: &Window) -> Option<&'static str> {
        self.drag_hover
            .get()
            .filter(|hover| hover.pointer == window.mouse_position())
            .and_then(|hover| hover.reason)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_drag_reason_is(&self, window: &Window, key: &str) -> bool {
        self.active_drag_reason(window) == self.i18n.get(key)
    }

    pub(super) fn ordered_accounts(&self) -> Vec<&AccountDto> {
        let mut rows = self.state.accounts.iter().collect::<Vec<_>>();
        rows.sort_by_key(|account| {
            crate::state::native_preferences::saved_order_position(
                &self.account_order,
                &account.account_id,
            )
        });
        rows
    }

    pub(super) fn drag_selection(&self, row: &MailSelection) -> Vec<MailSelection> {
        if self.state.checked.contains(&row.id) {
            self.candidates(true)
        } else {
            vec![row.clone()]
        }
    }

    pub(super) fn drag_source(
        &self,
        row: Stateful<Div>,
        payload: MailDrag,
        label: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme;
        let shell = cx.weak_entity();
        row.on_drag(payload, move |_, _, _, cx| {
            if let Some(shell) = shell.upgrade() {
                shell.read(cx).drag_hover.set(None);
            }
            cx.new(|_| DragBadge {
                label: label.clone(),
                theme,
            })
        })
    }

    pub(super) fn account_drag(
        &self,
        row: Stateful<Div>,
        id: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(account) = self
            .state
            .accounts
            .iter()
            .find(|account| account.account_id == id)
        else {
            return row;
        };
        let row = self.drag_source(
            row.relative(),
            MailDrag::Account(id.to_owned()),
            account.display_name.clone(),
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let row = {
            let target = format!("account-{id}");
            row.child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, (), _, _| crate::harness::record_polish_target(target, bounds),
                )
                .absolute()
                .inset_0(),
            )
        };
        let context_id = id.to_owned();
        let row = super::ui::context_menu::trigger(
            row,
            move |this, _, _| this.account_context_menu(&context_id),
            cx,
        );
        let hover_id = id.to_owned();
        let row = row.on_drag_move(cx.listener(
            move |this, event: &gpui_kit::DragMoveEvent<MailDrag>, _, cx| {
                let pointer = event.event.position;
                if !event.bounds.contains(&pointer) {
                    return;
                }
                let reason = match event.drag(cx) {
                    MailDrag::Account(source) if source != &hover_id => None,
                    MailDrag::Account(_) => Some(Denial::AlreadyThere.label(this.i18n)),
                    _ => Some(tr(this.i18n, "请投放到文件夹", "Drop onto a folder")),
                };
                this.drag_hover.set(Some(DragHover { pointer, reason }));
                cx.notify();
            },
        ));
        [DropZone::Before, DropZone::After]
            .into_iter()
            .fold(row, |row, zone| {
                let target = id.to_owned();
                let drop_target = target.clone();
                let theme = self.theme;
                row.child(
                    div()
                        .id(match zone {
                            DropZone::Before => "account-before",
                            _ => "account-after",
                        })
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(15.))
                        .map(|edge| match zone {
                            DropZone::Before => edge.top_0(),
                            _ => edge.bottom_0(),
                        })
                        .drag_over(move |style, payload: &MailDrag, _, _| {
                            if matches!(payload, MailDrag::Account(source) if source != &target) {
                                match zone {
                                    DropZone::Before => style.border_t_2(),
                                    _ => style.border_b_2(),
                                }
                                .border_color(rgb(theme.ring))
                            } else {
                                style.cursor_not_allowed()
                            }
                        })
                        .on_drop(cx.listener(move |this, payload: &MailDrag, window, cx| {
                            cx.stop_propagation();
                            let MailDrag::Account(source) = payload else {
                                return;
                            };
                            this.drop_account_at(source, &drop_target, zone, window, cx);
                        })),
                )
            })
    }

    fn drop_account_at(
        &mut self,
        source: &str,
        target: &str,
        zone: DropZone,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut order = self
            .ordered_accounts()
            .into_iter()
            .map(|account| account.account_id.clone())
            .collect();
        if reorder(&mut order, source, target, zone == DropZone::After) {
            self.account_order = order;
            self.persist_native(window, cx);
            cx.notify();
        }
    }

    pub(super) fn folder_drag(
        &self,
        row: Stateful<Div>,
        folder: &FolderDto,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = &folder.folder_id;
        let row = self.drag_source(
            row.relative(),
            MailDrag::Folder(id.clone()),
            folder.name.clone(),
            cx,
        );
        let hover_id = id.clone();
        let row = row.on_drag_move(cx.listener(
            move |this, event: &gpui_kit::DragMoveEvent<MailDrag>, _, cx| {
                let pointer = event.event.position;
                if event.bounds.contains(&pointer) {
                    let reason = this
                        .folder_drop_verdict(
                            event.drag(cx),
                            &hover_id,
                            folder_zone(event.bounds, pointer),
                        )
                        .err()
                        .map(|reason| reason.label(this.i18n));
                    this.drag_hover.set(Some(DragHover { pointer, reason }));
                    cx.notify();
                }
            },
        ));
        let row = self.folder_drop_zone(row, id, DropZone::Inside, cx);
        let edge = |id, zone| {
            self.folder_drop_zone(
                div()
                    .id(id)
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(FOLDER_EDGE)),
                &folder.folder_id,
                zone,
                cx,
            )
        };
        row.child(edge("folder-before", DropZone::Before).top_0())
            .child(edge("folder-after", DropZone::After).bottom_0())
    }

    fn folder_drop_zone(
        &self,
        row: Stateful<Div>,
        target: &str,
        zone: DropZone,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let weak = cx.weak_entity();
        let target = target.to_owned();
        let drop_target = target.clone();
        let theme = self.theme;
        row.drag_over(move |style, payload: &MailDrag, _, cx| {
            if weak.upgrade().is_some_and(|shell| {
                shell
                    .read(cx)
                    .folder_drop_verdict(payload, &target, zone)
                    .is_ok()
            }) {
                match (payload, zone) {
                    (MailDrag::Folder(_), DropZone::Before) => {
                        style.border_t_2().border_color(rgb(theme.ring))
                    }
                    (MailDrag::Folder(_), DropZone::After) => {
                        style.border_b_2().border_color(rgb(theme.ring))
                    }
                    _ => style.bg(rgb(theme.accent)),
                }
            } else {
                style
                    .cursor_not_allowed()
                    .bg(rgb(theme.secondary))
                    .border_l_2()
                    .border_color(rgb(theme.danger))
            }
        })
        .on_drop(cx.listener(move |this, payload: &MailDrag, window, cx| {
            cx.stop_propagation();
            this.drop_on_folder(payload, &drop_target, zone, window, cx);
        }))
    }

    fn folder_drop_verdict(
        &self,
        payload: &MailDrag,
        target: &str,
        zone: DropZone,
    ) -> Result<(), Denial> {
        let (account, folders, target) = self.drop_destination(target).ok_or(Denial::Missing)?;
        drop_verdict(
            payload,
            folders,
            target,
            zone,
            &account.protocol,
            self.writable() && !account.policy_read_only,
        )
    }

    fn drop_destination(&self, id: &str) -> Option<(&AccountDto, &[FolderDto], &FolderDto)> {
        self.state.accounts.iter().find_map(|account| {
            let folders = self.state.folders.get(&account.account_id)?;
            let target = folders.iter().find(|row| row.folder_id == id)?;
            Some((account, folders.as_slice(), target))
        })
    }

    fn drop_on_folder(
        &mut self,
        payload: &MailDrag,
        target: &str,
        zone: DropZone,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(reason) = self.folder_drop_verdict(payload, target, zone) {
            self.report(reason.label(self.i18n).to_owned(), cx);
            return;
        }
        match payload {
            MailDrag::Messages(rows) => self.operate(
                Operation::Move(target.to_owned()),
                rows.iter()
                    .filter(|row| row.folder_id != target)
                    .cloned()
                    .collect(),
                window,
                cx,
            ),
            MailDrag::Folder(source) => {
                let Some((_, folders, folder)) = self.drop_destination(target) else {
                    return;
                };
                let siblings =
                    super::folder_tree::folder_sequence(folders, &std::collections::HashSet::new());
                let new_parent_id = match zone {
                    DropZone::Inside => Some(target.to_owned()),
                    _ => folder.parent_id.clone(),
                };
                let before_folder_id = match zone {
                    DropZone::Inside => None,
                    DropZone::Before => Some(target.to_owned()),
                    DropZone::After => siblings
                        .into_iter()
                        .skip_while(|(row, _)| row.folder_id != target)
                        .skip(1)
                        .find(|(row, _)| row.parent_id == new_parent_id && row.folder_id != *source)
                        .map(|(row, _)| row.folder_id.clone()),
                };
                let request = FolderMoveRequestDto {
                    folder_id: source.clone(),
                    new_parent_id,
                    before_folder_id,
                    separator: String::new(),
                };
                self.join(
                    self.service.blocking(move || folder_move(request)),
                    window,
                    cx,
                    |this, result, window, cx| {
                        this.report(
                            result.map_or_else(
                                |error| super::drag_rules::folder_error(this.i18n, error),
                                |operation| {
                                    if operation.queued_sync_operation_id.is_some() {
                                        tr(
                                            this.i18n,
                                            "文件夹移动等待同步",
                                            "Folder move queued for sync",
                                        )
                                    } else {
                                        tr(this.i18n, "文件夹顺序已更新", "Folder order updated")
                                    }
                                    .to_owned()
                                },
                            ),
                            cx,
                        );
                        this.refresh_navigation(window, cx);
                    },
                );
            }
            MailDrag::Account(_) => {}
        }
    }
}

fn reorder(order: &mut Vec<String>, source: &str, target: &str, after: bool) -> bool {
    if source == target {
        return false;
    }
    let Some(from) = order.iter().position(|id| id == source) else {
        return false;
    };
    let Some(to) = order.iter().position(|id| id == target) else {
        return false;
    };
    let to = to + usize::from(after) - usize::from(from < to);
    if from == to {
        return false;
    }
    let value = order.remove(from);
    order.insert(to, value);
    true
}

#[cfg(test)]
mod tests {
    use super::{DropZone, folder_zone, reorder};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn folder_target_distinguishes_both_edges_and_center() {
        let row = Bounds::new(point(px(30.), px(40.)), size(px(180.), px(30.)));
        for (y, expected) in [
            (40., DropZone::Before),
            (46., DropZone::Before),
            (47., DropZone::Inside),
            (62., DropZone::Inside),
            (63., DropZone::After),
            (69., DropZone::After),
        ] {
            assert_eq!(folder_zone(row, point(px(120.), px(y))), expected);
        }
    }

    #[test]
    fn account_order_supports_before_after_and_noop() {
        let mut order = vec!["a".into(), "b".into(), "c".into()];
        assert!(reorder(&mut order, "a", "c", true));
        assert_eq!(order, ["b", "c", "a"]);
        assert!(reorder(&mut order, "a", "b", false));
        assert!(!reorder(&mut order, "b", "c", false));
        assert_eq!(order, ["a", "b", "c"]);
    }
}
