use super::*;
use gpui_component::{
    Icon, IconName as I, Sizable, input::Input, spinner::Spinner, tooltip::Tooltip,
};
use sessions::label;
use transcript::Block;

const BG: u32 = 0x17191d;
const SIDE: u32 = 0x121417;
const RAIL: u32 = 0x15171b;
const FIELD: u32 = 0x202328;
const LINE: u32 = 0x2b2e34;
const STROKE: u32 = 0x383d44;
const HOVER: u32 = 0x292d33;
const ACTIVE: u32 = 0x263531;
const FAINT: u32 = 0x818994;
const MUTED: u32 = 0xa2aab5;
const SOFT: u32 = 0xc9cfd6;
const TEXT: u32 = 0xeff1f4;
const MINT: u32 = 0x8be4c4;
const AMBER: u32 = 0xf5c181;
const RED: u32 = 0xff9a9f;
const CODE: u32 = 0x111316;
const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(target_os = "windows") {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1().min_w_0()
}
fn txt(size: f32, color: u32) -> Div {
    div().text_size(px(size)).text_color(rgb(color))
}
fn semibold(size: f32, color: u32) -> Div {
    txt(size, color).font_weight(FontWeight::SEMIBOLD)
}
fn dot(color: u32) -> Div {
    div()
        .size(px(7.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}
fn icon(which: I, sz: f32, tint: u32) -> Icon {
    Icon::new(which).size(px(sz)).text_color(rgb(tint))
}
fn logo(sz: f32) -> Svg {
    svg()
        .path("lattice.svg")
        .size(px(sz))
        .flex_shrink_0()
        .text_color(rgb(MINT))
}
fn button(id: impl Into<ElementId>) -> Stateful<Div> {
    row()
        .id(id)
        .flex_shrink_0()
        .gap_2()
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(HOVER)))
}
fn icon_button(id: impl Into<ElementId>, which: I, hint: &'static str) -> Stateful<Div> {
    button(id)
        .size(px(30.))
        .justify_center()
        .child(icon(which, 16., MUTED))
        .tooltip(move |w, c| Tooltip::new(hint).build(w, c))
}
fn primary(id: &'static str) -> Stateful<Div> {
    row()
        .id(id)
        .h(px(36.))
        .px_3()
        .gap_2()
        .rounded(px(9.))
        .justify_center()
        .cursor_pointer()
        .bg(rgb(MINT))
        .hover(|s| s.bg(rgb(0xacf1da)))
        .text_color(rgb(0x10251f))
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(13.))
}
fn key(key: &'static str) -> Div {
    txt(11., MUTED)
        .rounded(px(5.))
        .px_1p5()
        .py_0p5()
        .bg(rgb(0x23262b))
        .child(key)
}
fn shortcut(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}
fn status(ok: Option<bool>) -> AnyElement {
    match ok {
        Some(true) => icon(I::CircleCheck, 15., MINT).into_any_element(),
        Some(false) => icon(I::CircleX, 15., RED).into_any_element(),
        None => Spinner::new()
            .small()
            .color(rgb(MINT).into())
            .into_any_element(),
    }
}
fn tool_icon(name: &str) -> I {
    match name.to_lowercase().as_str() {
        "bash" | "shell" | "exec" | "python" => I::SquareTerminal,
        "read" | "edit" | "write" | "patch" => I::File,
        "grep" | "find" | "search" => I::Search,
        "task" | "agent" => I::Bot,
        _ => I::Frame,
    }
}
fn tool_name(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "read" => "Чтение".into(),
        "edit" => "Правка".into(),
        "write" => "Запись".into(),
        "bash" | "shell" => "Команда".into(),
        "grep" | "find" | "search" => "Поиск".into(),
        "task" => "Субагент".into(),
        _ => label(name, 24),
    }
}
fn tool_hint(value: &str) -> String {
    let trimmed = value.trim();
    if let Ok(doc) = serde_json::from_str::<serde_json::Value>(trimmed) {
        for k in [
            "path",
            "file",
            "command",
            "cmd",
            "pattern",
            "query",
            "description",
            "prompt",
        ] {
            if let Some(s) = doc.get(k).and_then(|v| v.as_str()) {
                return label(s, 140);
            }
        }
    }
    label(trimmed, 140)
}

impl Lattice {
    fn status(&self) -> (u32, &'static str) {
        #[cfg(windows)]
        if !self.demo {
            if self.runtime.status.is_some() {
                return (AMBER, "Подготовка OMP");
            }
            if self.runtime.exe.is_none() {
                return (RED, "Нужна загрузка");
            }
            if !self.has_project() {
                return (MINT, "Готов к работе");
            }
        }
        if self.demo {
            (AMBER, "Деморежим")
        } else if !self.has_project() {
            (FAINT, "Нет проекта")
        } else if self.run.client.is_none() {
            (RED, "Нет связи")
        } else if !self.run.ready {
            (AMBER, "Подключение")
        } else if !self.run.questions.is_empty() {
            (AMBER, "Нужен ответ")
        } else if self.run.stopping {
            (AMBER, "Остановка")
        } else if self.run.busy {
            (MINT, "Работает")
        } else {
            (MINT, "Подключён")
        }
    }

    fn sidebar_view(&self, cx: &mut Context<Self>) -> Div {
        let (color, state) = self.status();
        let query = if self.searching {
            self.search.read(cx).value().to_lowercase()
        } else {
            String::new()
        };
        let mut chats = col()
            .id("session-list")
            .min_h_0()
            .flex_1()
            .px_3()
            .gap_1()
            .overflow_y_scroll();
        let mut count = 0;
        for (index, s) in std::iter::once(&self.session)
            .chain(self.recent.iter())
            .enumerate()
        {
            if s.project.as_os_str().is_empty() {
                continue;
            }
            let active = index == 0;
            let title = s.title();
            if !title.to_lowercase().contains(&query) {
                continue;
            }
            count += 1;
            let folder = s.folder();
            let folder_hint = format!("{} · {}", title, s.project.to_string_lossy());
            let contents = col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    txt(13., if active { TEXT } else { SOFT })
                        .truncate()
                        .child(label(&title, 19)),
                )
                .child(
                    txt(11., if active { 0x9ebfb3 } else { FAINT })
                        .truncate()
                        .child(label(&folder, 22)),
                );
            let chat = button(("chat", index))
                .px(px(11.))
                .py(px(9.))
                .gap(px(10.))
                .w_full()
                .when(active, |c| c.bg(rgb(ACTIVE)))
                .child(icon(
                    if active {
                        I::GalleryVerticalEnd
                    } else {
                        I::PanelBottom
                    },
                    14.,
                    if active { MINT } else { FAINT },
                ))
                .child(contents)
                .tooltip(move |w, c| Tooltip::new(folder_hint.clone()).build(w, c))
                .on_click(cx.listener(move |v, _, w, c| {
                    if index > 0 {
                        v.open_recent(index - 1, w, c)
                    } else {
                        v.focus_current(w, c)
                    }
                }));
            chats = chats.child(chat);
        }
        if count == 0 {
            chats = chats.child(txt(12., FAINT).px_2().py_3().line_height(px(19.)).child(
                if self.searching {
                    "Ничего не найдено"
                } else {
                    "Здесь появятся твои чаты"
                },
            ));
        }
        let search = if self.searching {
            row()
                .mx_3()
                .mb_3()
                .bg(rgb(FIELD))
                .border_1()
                .border_color(rgb(STROKE))
                .rounded(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(Input::new(&self.search).small().appearance(false)),
                )
                .child(
                    icon_button("search-close", I::Close, "Закрыть поиск")
                        .on_click(cx.listener(|v, _, w, c| v.search_sessions(w, c))),
                )
        } else {
            row()
                .mx_3()
                .mb_2()
                .px_2()
                .h(px(30.))
                .child(semibold(12., FAINT).child("Недавние"))
                .child(space())
                .child(
                    icon_button("find", I::Search, shortcut("Поиск  ⌘K", "Поиск  Ctrl+K"))
                        .on_click(cx.listener(|v, _, w, c| v.search_sessions(w, c))),
                )
        };
        col()
            .h_full()
            .w(px(236.))
            .flex_shrink_0()
            .bg(rgb(SIDE))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .h(px(65.))
                    .flex_shrink_0()
                    .px(px(19.))
                    .gap(px(10.))
                    .child(logo(28.))
                    .child(semibold(20., TEXT).child("Lattice"))
                    .child(space())
                    .child(
                        icon_button("collapse", I::PanelLeftClose, "Скрыть чаты").on_click(
                            cx.listener(|v, _, _, c| {
                                v.sidebar = false;
                                c.notify();
                            }),
                        ),
                    ),
            )
            .child(
                col()
                    .px_3()
                    .pt_2()
                    .pb_4()
                    .gap_1()
                    .child(
                        button("new")
                            .h(px(39.))
                            .px_3()
                            .bg(rgb(FIELD))
                            .border_1()
                            .border_color(rgb(LINE))
                            .child(icon(I::Plus, 17., MINT))
                            .child(semibold(13., TEXT).child("Новый чат"))
                            .child(space())
                            .child(key(shortcut("⌘N", "Ctrl N")))
                            .on_click(cx.listener(|v, _, w, c| v.new_chat(w, c))),
                    )
                    .child(
                        button("open")
                            .h(px(37.))
                            .px_3()
                            .child(icon(I::FolderOpen, 16., MUTED))
                            .child(txt(13., SOFT).child("Открыть проект"))
                            .child(space())
                            .child(txt(11., FAINT).child(shortcut("⌘O", "Ctrl O")))
                            .on_click(cx.listener(|v, _, w, c| v.pick_project(w, c))),
                    ),
            )
            .child(search)
            .child(chats)
            .child(
                row()
                    .h(px(72.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        row()
                            .size(px(33.))
                            .rounded(px(10.))
                            .bg(rgb(FIELD))
                            .justify_center()
                            .child(icon(I::Bot, 18., SOFT)),
                    )
                    .child(
                        col()
                            .gap(px(3.))
                            .child(semibold(13., TEXT).child("Oh My Pi"))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(dot(color))
                                    .child(txt(11., MUTED).child(state)),
                            ),
                    )
                    .child(space())
                    .when(self.has_project() && !self.demo && self.idle(), |el| {
                        el.child(
                            icon_button("reconnect", I::Redo2, "Переподключиться")
                                .on_click(cx.listener(|v, _, w, c| v.connect(w, c))),
                        )
                    })
                    .when(!self.has_project() || self.demo, |el| {
                        el.child(
                            icon_button(
                                "omp-help",
                                I::ExternalLink,
                                "Открыть документацию Oh My Pi",
                            )
                            .on_click(|_, _, cx| {
                                cx.open_url("https://github.com/can1357/oh-my-pi")
                            }),
                        )
                    }),
            )
    }

    fn header(
        &self,
        show_side: bool,
        show_rail: bool,
        middle_width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let full_path = self.session.project.to_string_lossy().to_string();
        let short = middle_width < 680.;
        let header_chars = if short {
            if show_side { 21 } else { 15 }
        } else {
            43
        };
        let folder_chars = if short { 10 } else { 16 };
        row()
            .h(px(62.))
            .px_4()
            .gap_2()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(LINE))
            .when(!show_side, |el| {
                el.child(
                    icon_button("show-sidebar", I::PanelLeftOpen, "Показать чаты").on_click(
                        cx.listener(|v, _, _, c| {
                            v.sidebar = true;
                            c.notify();
                        }),
                    ),
                )
                .child(
                    icon_button("add-tab", I::Plus, "Новый чат")
                        .on_click(cx.listener(|v, _, w, c| v.new_chat(w, c))),
                )
            })
            .when(self.has_project(), |el| {
                el.child(
                    button("change-project")
                        .px_2()
                        .py_1p5()
                        .max_w(px(185.))
                        .child(icon(I::Folder, 16., MUTED))
                        .child(
                            semibold(13., SOFT)
                                .min_w_0()
                                .truncate()
                                .child(label(&self.session.folder(), folder_chars)),
                        )
                        .tooltip(move |w, c| Tooltip::new(full_path.clone()).build(w, c))
                        .on_click(cx.listener(|v, _, w, c| v.pick_project(w, c))),
                )
                .child(icon(I::ChevronRight, 13., FAINT))
                .child(
                    semibold(13., TEXT)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(label(&self.session.title(), header_chars)),
                )
            })
            .when(!self.has_project(), |el| {
                el.child(semibold(14., SOFT).pl_2().child("Рабочее пространство"))
                    .child(space())
            })
            .when(self.demo, |el| {
                el.child(
                    txt(11., AMBER)
                        .rounded(px(6.))
                        .px_2()
                        .py_1()
                        .bg(rgb(0x332c23))
                        .child("ДЕМО"),
                )
            })
            .when(!self.session.items.is_empty(), |el| {
                el.child(
                    icon_button("copy-all", I::Copy, "Скопировать чат").on_click(cx.listener(
                        |v, _, _, c| {
                            let text = v
                                .session
                                .items
                                .iter()
                                .filter_map(|m| match m {
                                    Item::User(s) => Some(format!("Вы:\n{s}")),
                                    Item::Assistant(s) => Some(format!("Oh My Pi:\n{s}")),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("\n\n");
                            c.write_to_clipboard(ClipboardItem::new_string(text));
                            v.flash("Чат скопирован", c);
                        },
                    )),
                )
            })
            .child(
                icon_button(
                    "toggle-inspector",
                    if show_rail {
                        I::PanelRightClose
                    } else {
                        I::PanelRightOpen
                    },
                    if show_rail {
                        "Скрыть активность"
                    } else {
                        "Показать активность"
                    },
                )
                .when(show_rail, |el| el.bg(rgb(HOVER)))
                .on_click(cx.listener(move |v, _, w, c| {
                    v.rail = !show_rail;
                    if v.rail && w.viewport_size().width < px(1060.) {
                        v.sidebar = false;
                    }
                    c.notify();
                })),
            )
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let tools = self
            .session
            .items
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, Item::Tool { .. }))
            .collect::<Vec<_>>();
        let mut steps = col()
            .id("live-steps")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .gap_1();
        if tools.is_empty() {
            steps = steps.child(
                txt(12., FAINT)
                    .line_height(px(19.))
                    .p_2()
                    .child("Здесь будут видны действия агента с файлами и командами."),
            );
        }
        let count = tools.len();
        for (index, tool) in tools {
            let Item::Tool {
                name,
                input,
                output,
                ok,
                ..
            } = tool
            else {
                continue;
            };
            let hint = tool_hint(input);
            let info = if hint.is_empty() {
                label(output, 80)
            } else {
                hint
            };
            let row = button(("step", index))
                .items_start()
                .w_full()
                .gap(px(10.))
                .p_2()
                .child(div().pt(px(2.)).child(status(*ok)))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(semibold(12., SOFT).truncate().child(tool_name(name)))
                        .when(!info.is_empty(), |el| {
                            el.child(
                                txt(11., MUTED)
                                    .font_family(MONO)
                                    .line_clamp(2)
                                    .line_height(px(17.))
                                    .child(info),
                            )
                        }),
                )
                .on_click(cx.listener(move |v, _, _, c| {
                    v.expanded.insert(index);
                    v.scroll.scroll_to_top_of_item(index);
                    c.notify();
                }));
            steps = steps.child(row);
        }
        let folder = if self.has_project() {
            self.session.project.to_string_lossy().to_string()
        } else {
            "Не выбран".into()
        };
        let model = if self.demo {
            "Локальный пример".into()
        } else if self.run.model.is_empty() {
            "По умолчанию".into()
        } else {
            self.run.model.clone()
        };
        let (color, state) = self.status();
        col()
            .h_full()
            .w(px(252.))
            .flex_shrink_0()
            .bg(rgb(RAIL))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .h(px(62.))
                    .flex_shrink_0()
                    .gap_2()
                    .px_5()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(semibold(14., TEXT).child("Активность"))
                    .child(space())
                    .child(dot(color))
                    .child(txt(11., MUTED).child(state)),
            )
            .child(
                col()
                    .p_5()
                    .gap_4()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        col()
                            .gap_1p5()
                            .child(txt(12., FAINT).child("Проект"))
                            .child(
                                row().gap_2().child(icon(I::Folder, 15., 0x9caeed)).child(
                                    txt(12., SOFT)
                                        .flex_1()
                                        .min_w_0()
                                        .line_clamp(3)
                                        .child(folder),
                                ),
                            ),
                    )
                    .child(
                        col()
                            .gap_1p5()
                            .child(txt(12., FAINT).child("Модель"))
                            .child(row().gap_2().child(icon(I::Bot, 15., MINT)).child(
                                txt(12., SOFT).flex_1().min_w_0().line_clamp(2).child(model),
                            )),
                    ),
            )
            .child(
                row()
                    .px_5()
                    .pt_5()
                    .pb_2()
                    .gap_2()
                    .child(semibold(12., MUTED).child("Инструменты"))
                    .child(
                        txt(11., SOFT)
                            .bg(rgb(HOVER))
                            .rounded(px(5.))
                            .px_1p5()
                            .py_0p5()
                            .child(count.to_string()),
                    ),
            )
            .child(steps)
            .child(
                col()
                    .p_5()
                    .gap_2p5()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(semibold(12., MUTED).child("Быстрые команды"))
                    .children(
                        [
                            ("Найти чат", shortcut("⌘K", "Ctrl K")),
                            ("Путь к папке", shortcut("⌘L", "Ctrl L")),
                            ("Активность", shortcut("⌘J", "Ctrl J")),
                        ]
                        .into_iter()
                        .map(|(what, keys)| {
                            row()
                                .child(txt(12., MUTED).child(what))
                                .child(space())
                                .child(key(keys))
                        }),
                    ),
            )
    }

    fn home(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.has_project();
        let prompt = if !selected {
            "Открой проект"
        } else if self.run.ready {
            "С чего начнём?"
        } else if self.run.client.is_none() {
            "Нужен Oh My Pi"
        } else {
            "Запускаю Oh My Pi…"
        };
        let sub = if !selected {
            "Выбери папку, с которой будет работать Oh My Pi."
        } else if self.run.ready {
            "Выбери идею или опиши свою задачу."
        } else if self.run.client.is_none() {
            "Установи и настрой локальный omp, затем подключись снова."
        } else {
            "Подключаюсь к локальному процессу."
        };
        #[cfg(windows)]
        let (prompt, sub) = if self.runtime.status.is_some() && selected {
            (
                "Готовлю Oh My Pi",
                "Подключусь к выбранному проекту автоматически.",
            )
        } else if selected && !self.run.ready && self.run.client.is_none() {
            (
                "Нет подключения",
                "Проверь настройки Oh My Pi и повтори подключение.",
            )
        } else {
            (prompt, sub)
        };
        let mut home = col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .child(
                row()
                    .size(px(65.))
                    .rounded(px(20.))
                    .justify_center()
                    .bg(rgb(0x20312e))
                    .border_1()
                    .border_color(rgb(0x314941))
                    .child(logo(42.)),
            )
            .child(semibold(27., TEXT).text_center().mt_2().child(prompt))
            .child(txt(14., MUTED).text_center().child(sub));
        #[cfg(windows)]
        if self.runtime.status.is_some() && selected {
            return home;
        }
        if !selected {
            home = home
                .child(
                    primary("start")
                        .mt_3()
                        .h(px(42.))
                        .px_5()
                        .child(icon(I::FolderOpen, 17., 0x17372d))
                        .child("Выбрать папку")
                        .on_click(cx.listener(|v, _, w, c| v.pick_project(w, c))),
                )
                .child(
                    txt(12., FAINT)
                        .text_center()
                        .child("Открывай только проекты, которым доверяешь."),
                )
                .child(
                    button("preview")
                        .px_3()
                        .py_2()
                        .child(icon(I::Eye, 15., MUTED))
                        .child(txt(13., SOFT).child("Посмотреть демо без OMP"))
                        .on_click(cx.listener(|v, _, w, c| v.begin_demo(w, c))),
                );
        } else if self.run.ready {
            let choices = [
                (
                    I::Map,
                    "Разобрать проект",
                    "Объясни структуру проекта и назови главные точки входа. Ничего не меняй.",
                ),
                (
                    I::Inspector,
                    "Проверить изменения",
                    "Проведи ревью текущего git diff. Сначала покажи ошибки и риски с путями к файлам.",
                ),
                (
                    I::CircleCheck,
                    "Продумать тесты",
                    "Предложи подходящие тесты для последних изменений. Пока ничего не меняй.",
                ),
            ];
            let mut list = col().mt_3().gap_2().w_full().max_w(px(400.));
            for (i, (ic, title, prompt)) in choices.into_iter().enumerate() {
                list = list.child(
                    button(("idea", i))
                        .w_full()
                        .h(px(43.))
                        .px_3()
                        .bg(rgb(FIELD))
                        .border_1()
                        .border_color(rgb(LINE))
                        .child(icon(ic, 16., MINT))
                        .child(txt(13., SOFT).child(title))
                        .child(space())
                        .child(icon(I::ArrowRight, 14., FAINT))
                        .on_click(cx.listener(move |v, _, w, c| {
                            v.composer.update(c, |input, c| {
                                input.set_value("", w, c);
                                input.insert(prompt, w, c);
                                input.focus(w, c);
                            });
                        })),
                );
            }
            home = home.child(list);
        } else if self.run.client.is_none() {
            home = home.child(
                row()
                    .gap_3()
                    .mt_3()
                    .child(
                        primary("retry")
                            .child("Подключиться")
                            .on_click(cx.listener(|v, _, w, c| v.connect(w, c))),
                    )
                    .child(
                        button("help")
                            .p_2()
                            .child(txt(13., SOFT).child("Помощь OMP"))
                            .child(icon(I::ExternalLink, 14., FAINT))
                            .on_click(|_, _, c| c.open_url("https://github.com/can1357/oh-my-pi")),
                    ),
            );
        }
        home
    }

    fn assistant(&self, index: usize, text: &str, cx: &mut Context<Self>) -> Div {
        let full = text.to_owned();
        let mut body = col()
            .flex_1()
            .min_w_0()
            .gap(px(11.))
            .overflow_hidden()
            .child(
                row()
                    .h(px(24.))
                    .gap_2()
                    .child(semibold(13., TEXT).child("Oh My Pi"))
                    .child(space())
                    .child(
                        icon_button(("copy", index), I::Copy, "Скопировать ответ").on_click(
                            cx.listener(move |v, _, _, c| {
                                c.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                                v.flash("Ответ скопирован", c);
                            }),
                        ),
                    ),
            );
        for (n, block) in transcript::parse(text).into_iter().enumerate() {
            body = match block {
                Block::Text(t) => body.child(
                    txt(15., 0xdce0e5)
                        .w_full()
                        .line_height(px(23.))
                        .child(transcript::inline(&t)),
                ),
                Block::Heading(t) => body.child(
                    semibold(17., TEXT)
                        .line_height(px(25.))
                        .child(transcript::inline(&t)),
                ),
                Block::Code { language, source } => {
                    let code = transcript::code(source.trim_end_matches('\n'), &language);
                    body.child(
                        col()
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(10.))
                            .bg(rgb(CODE))
                            .border_1()
                            .border_color(rgb(LINE))
                            .child(
                                row()
                                    .h(px(33.))
                                    .pl_3()
                                    .pr_1()
                                    .bg(rgb(0x1d2025))
                                    .child(txt(11., MUTED).font_family(MONO).child(language))
                                    .child(space())
                                    .child(
                                        icon_button(("copy-code", n), I::Copy, "Скопировать код")
                                            .on_click(cx.listener(move |v, _, _, c| {
                                                c.write_to_clipboard(ClipboardItem::new_string(
                                                    source.clone(),
                                                ));
                                                v.flash("Код скопирован", c);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("code", n))
                                    .overflow_x_scroll()
                                    .px_3()
                                    .py_3()
                                    .font_family(MONO)
                                    .text_size(px(13.))
                                    .line_height(px(21.))
                                    .text_color(rgb(SOFT))
                                    .whitespace_nowrap()
                                    .child(code),
                            ),
                    )
                }
            };
        }
        row()
            .items_start()
            .w_full()
            .gap(px(12.))
            .py_3()
            .child(logo(25.))
            .child(body)
    }

    fn message(&self, index: usize, item: &Item, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut block = col()
            .id(("msg", index))
            .w_full()
            .max_w(px(835.))
            .flex_shrink_0();
        match item {
            Item::User(text) => {
                block = block.child(
                    row().w_full().justify_end().py_3().child(
                        txt(15., TEXT)
                            .line_height(px(23.))
                            .rounded(px(16.))
                            .bg(rgb(0x292f36))
                            .max_w(relative(0.87))
                            .px_4()
                            .py_3()
                            .overflow_hidden()
                            .child(text.clone()),
                    ),
                );
            }
            Item::Assistant(text) => block = block.child(self.assistant(index, text, cx)),
            Item::Notice(text) => {
                block = block.child(txt(12., MUTED).py_2().text_center().child(text.clone()))
            }
            Item::Tool {
                name,
                ok,
                input,
                output,
                ..
            } => {
                let expanded = self.expanded.contains(&index);
                let mut tool = col()
                    .ml(px(37.))
                    .my(px(2.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(0x1c1f23))
                    .child(
                        button("tool")
                            .w_full()
                            .h(px(36.))
                            .gap_2p5()
                            .px_3()
                            .child(icon(tool_icon(name), 15., 0xa7b9da))
                            .child(semibold(12., SOFT).child(tool_name(name)))
                            .child(
                                txt(12., MUTED)
                                    .font_family(MONO)
                                    .truncate()
                                    .flex_1()
                                    .min_w_0()
                                    .child(tool_hint(input)),
                            )
                            .child(status(*ok))
                            .child(icon(
                                if expanded {
                                    I::ChevronUp
                                } else {
                                    I::ChevronDown
                                },
                                14.,
                                FAINT,
                            ))
                            .on_click(cx.listener(move |v, _, _, c| {
                                if !v.expanded.remove(&index) {
                                    v.expanded.insert(index);
                                }
                                c.notify();
                            })),
                    );
                if expanded {
                    let mut details = col()
                        .id("details")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .p_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(rgb(LINE));
                    for (title, value) in [("Запрос", input), ("Результат", output)]
                    {
                        if value.is_empty() {
                            continue;
                        }
                        details = details.child(semibold(11., FAINT).child(title)).child(
                            txt(12., SOFT)
                                .font_family(MONO)
                                .line_height(px(19.))
                                .child(transcript::code(value, "diff")),
                        );
                    }
                    if input.is_empty() && output.is_empty() {
                        details = details.child(txt(12., MUTED).child("Нет подробностей"));
                    }
                    tool = tool.child(details);
                }
                block = block.child(tool);
            }
        }
        block
    }

    fn messages(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut main = col()
            .id("messages")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .px_6()
            .py_4()
            .overflow_y_scroll();
        if self.session.items.is_empty() {
            return main.child(self.home(cx));
        }
        for (ix, item) in self.session.items.iter().enumerate() {
            main = main.child(self.message(ix, item, cx));
        }
        if self.run.busy {
            let text = if self.run.stopping {
                "Останавливаю…"
            } else if !self.run.questions.is_empty() {
                "Жду ответа"
            } else {
                "Работаю…"
            };
            main = main.child(
                row()
                    .w_full()
                    .max_w(px(835.))
                    .pl(px(37.))
                    .gap_2()
                    .my_3()
                    .flex_shrink_0()
                    .child(Spinner::new().small().color(rgb(MINT).into()))
                    .child(txt(12., MUTED).child(text)),
            );
        }
        main
    }

    fn question(&self, q: &Question, cx: &mut Context<Self>) -> Div {
        let mut choices = row().flex_wrap().gap_2();
        for (n, value) in q.options.iter().enumerate() {
            let reply = value.clone();
            let id = q.id.clone();
            let caption = match value.as_str() {
                "Allow" => "Разрешить".to_owned(),
                "Approve" => "Разрешить один раз".to_owned(),
                _ if value.starts_with("Approve ") && value.ends_with(" for this session") => {
                    let scope = value
                        .trim_start_matches("Approve ")
                        .trim_end_matches(" for this session");
                    format!("Разрешить {scope} на всю сессию")
                }
                "Deny" => "Отклонить".to_owned(),
                _ => value.clone(),
            };
            choices = choices.child(
                button(("answer", n))
                    .px_3()
                    .py_2()
                    .bg(rgb(HOVER))
                    .max_w_full()
                    .child(
                        semibold(
                            13.,
                            if value == "Allow" || value == "Approve" {
                                MINT
                            } else {
                                TEXT
                            },
                        )
                        .child(caption),
                    )
                    .on_click(cx.listener(move |v, _, w, c| {
                        if v.run.questions.front().is_some_and(|q| q.id == id) {
                            v.respond(Some(&reply), w, c)
                        }
                    })),
            );
        }
        let mut panel = col()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(0x615035))
            .bg(rgb(0x28251f))
            .p_3()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(icon(I::TriangleAlert, 15., AMBER))
                    .child(semibold(13., AMBER).child("Запрос Oh My Pi"))
                    .child(space())
                    .child(
                        button("cancel")
                            .px_2()
                            .py_1()
                            .child(txt(12., SOFT).child("Отмена"))
                            .on_click(cx.listener(|v, _, w, c| v.respond(None, w, c))),
                    ),
            )
            .child(
                div()
                    .id("question")
                    .max_h(px(115.))
                    .overflow_y_scroll()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .child(q.title.clone()),
            );
        if q.options.is_empty() {
            panel = panel.child(
                row()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.answer)))
                    .child(
                        primary("send-answer")
                            .child("Ответить")
                            .on_click(cx.listener(|v, _, w, c| v.submit_answer(w, c))),
                    ),
            );
        } else {
            panel = panel.child(
                div()
                    .id("options")
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .child(choices),
            );
        }
        panel
    }

    fn compose(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let focused = self.composer.read(cx).focus_handle(cx).is_focused(window);
        let nonempty = !self.composer.read(cx).value().trim().is_empty();
        let sending = self.run.ready && self.idle() && nonempty;
        let model = if self.run.model.is_empty() {
            "Модель OMP".into()
        } else {
            self.run.model.clone()
        };
        let mut controls = row()
            .w_full()
            .gap_2()
            .child(
                button("model")
                    .px_2()
                    .py_1p5()
                    .max_w(px(260.))
                    .gap_2()
                    .child(icon(I::Bot, 16., if self.run.ready { MINT } else { FAINT }))
                    .child(txt(12., SOFT).min_w_0().truncate().child(model))
                    .child(icon(I::ChevronsUpDown, 13., MUTED))
                    .tooltip(|w, c| Tooltip::new("Переключить на следующую модель OMP").build(w, c))
                    .on_click(cx.listener(|v, _, _, c| v.cycle(c))),
            )
            .child(space());
        if self.run.busy {
            controls = controls.child(
                button("stop")
                    .h(px(33.))
                    .px_3()
                    .bg(rgb(0x402a2e))
                    .child(div().size(px(10.)).rounded(px(2.)).bg(rgb(RED)))
                    .child(txt(12., RED).child(if self.run.stopping {
                        "Остановка…"
                    } else {
                        "Стоп"
                    }))
                    .on_click(cx.listener(|v, _, _, c| v.stop(c))),
            );
        } else {
            controls = controls.child(
                row()
                    .id("send")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .size(px(33.))
                    .rounded_full()
                    .justify_center()
                    .bg(rgb(if sending { MINT } else { 0x363c43 }))
                    .hover(move |s| s.bg(rgb(if sending { 0xa8f3da } else { 0x40464e })))
                    .child(icon(
                        I::ArrowUp,
                        19.,
                        if sending { 0x17372d } else { 0xa5abb3 },
                    ))
                    .tooltip(|w, c| Tooltip::new("Отправить · Enter").build(w, c))
                    .on_click(cx.listener(|v, _, w, c| v.send(w, c))),
            );
        }
        col()
            .gap_2()
            .w_full()
            .child(
                col()
                    .w_full()
                    .px(px(11.))
                    .py(px(10.))
                    .gap_2()
                    .rounded(px(17.))
                    .border_1()
                    .border_color(rgb(if focused { 0x57736a } else { STROKE }))
                    .bg(rgb(FIELD))
                    .child(
                        div().w_full().min_h(px(50.)).child(
                            Input::new(&self.composer)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false),
                        ),
                    )
                    .child(controls),
            )
            .child(
                row()
                    .gap_2()
                    .px_1()
                    .child(txt(11., FAINT).truncate().child(if self.run.busy {
                        "Esc   Остановить"
                    } else {
                        "Enter   Отправить"
                    }))
                    .child(space())
                    .child(
                        txt(11., FAINT)
                            .truncate()
                            .child("Shift + Enter   Новая строка"),
                    ),
            )
    }
    fn footer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap_2().w_full().max_w(px(835.));
        #[cfg(windows)]
        if !self.demo {
            if let Some(label) = &self.runtime.status {
                body = body.child(
                    row()
                        .gap_2()
                        .justify_center()
                        .child(dot(AMBER))
                        .child(txt(13., MINT).child(label.clone())),
                );
            } else if self.runtime.exe.is_none() {
                body = body.child(
                    row().justify_center().child(
                        button("download-again")
                            .px_3()
                            .py_2()
                            .child(icon(I::Redo2, 15., MINT))
                            .child(txt(13., MINT).child("Повторить загрузку OMP"))
                            .on_click(cx.listener(|v, _, _, c| v.prepare_omp(c))),
                    ),
                );
            } else if self.idle()
                && (!self.has_project()
                    || !self.run.ready
                    || self.run.model.is_empty()
                    || self.error.is_some())
            {
                body = body.child(
                    row()
                        .justify_center()
                        .gap_2()
                        .child(
                            button("login-omp")
                                .px_3()
                                .py_2()
                                .child(icon(I::ExternalLink, 14., MINT))
                                .child(txt(12., MINT).child("Настроить OMP"))
                                .tooltip(|w, c| {
                                    Tooltip::new("Открыть Oh My Pi для /login и /model").build(w, c)
                                })
                                .on_click(cx.listener(|v, _, _, c| v.login_omp(c))),
                        )
                        .child(txt(12., MUTED).child("Вход и выбор модели")),
                );
            }
        }
        if let Some(error) = &self.error {
            body = body.child(
                row()
                    .gap_2()
                    .p_2()
                    .rounded(px(9.))
                    .bg(rgb(0x36282b))
                    .child(icon(I::TriangleAlert, 15., RED))
                    .child(
                        div()
                            .id("error")
                            .min_w_0()
                            .flex_1()
                            .max_h(px(80.))
                            .overflow_y_scroll()
                            .child(txt(12., 0xf4c0c5).line_height(px(18.)).child(error.clone())),
                    )
                    .when(self.has_project() && self.idle() && !self.run.ready, |d| {
                        d.child(
                            button("try-again")
                                .px_2()
                                .py_1()
                                .child(txt(12., SOFT).child("Повторить"))
                                .on_click(cx.listener(|v, _, w, c| v.connect(w, c))),
                        )
                    })
                    .child(
                        icon_button("clear-error", I::Close, "Закрыть").on_click(cx.listener(
                            |v, _, _, c| {
                                v.error = None;
                                c.notify();
                            },
                        )),
                    ),
            );
        } else if let Some((note, _)) = &self.toast {
            body = body.child(txt(12., MINT).text_center().child(note.clone()));
        }
        if let Some(q) = self.run.questions.front() {
            body = body.child(self.question(q, cx));
        } else if self.ask_path || !self.has_project() {
            body = body.child(
                row()
                    .gap_2()
                    .w_full()
                    .bg(rgb(FIELD))
                    .border_1()
                    .border_color(rgb(STROKE))
                    .rounded(px(12.))
                    .p_2()
                    .child(
                        icon_button("folder", I::FolderOpen, "Выбрать папку")
                            .on_click(cx.listener(|v, _, w, c| v.pick_project(w, c))),
                    )
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.path_input)
                                .appearance(false)
                                .bordered(false),
                        ),
                    )
                    .when(self.has_project(), |el| {
                        el.child(icon_button("dismiss-path", I::Close, "Отмена").on_click(
                            cx.listener(|v, _, w, c| {
                                v.ask_path = false;
                                v.focus_current(w, c);
                                c.notify();
                            }),
                        ))
                    })
                    .child(
                        primary("open-path")
                            .child("Открыть")
                            .on_click(cx.listener(|v, _, w, c| v.typed_path(w, c))),
                    ),
            );
        } else if self.demo {
            body = body.child(
                row()
                    .gap_2()
                    .p_3()
                    .rounded(px(12.))
                    .bg(rgb(FIELD))
                    .child(icon(I::Info, 16., AMBER))
                    .child(
                        txt(13., SOFT)
                            .flex_1()
                            .min_w_0()
                            .child("Демонстрация. Агент не запущен."),
                    )
                    .child(
                        primary("demo-exit")
                            .child("Открыть свой проект")
                            .on_click(cx.listener(|v, _, w, c| v.pick_project(w, c))),
                    ),
            );
        } else {
            body = body.child(self.compose(window, cx));
        }
        col()
            .items_center()
            .w_full()
            .flex_shrink_0()
            .px_6()
            .pt_2()
            .pb_4()
            .child(body)
    }
}

impl Render for Lattice {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let show_side = self.sidebar;
        let show_rail = self.rail && (!show_side || width >= px(1060.));
        let middle_width = f32::from(width)
            - if show_side { 236. } else { 0. }
            - if show_rail { 252. } else { 0. };
        let header = self.header(show_side, show_rail, middle_width, cx);
        let workspace = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .child(self.messages(cx))
            .child(self.footer(window, cx));
        row()
            .size_full()
            .overflow_hidden()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .track_focus(&self.anchor)
            .key_context("Lattice")
            .capture_action(cx.listener(Self::on_enter))
            .capture_action(cx.listener(Self::escape))
            .on_action(cx.listener(|v, _: &NewChat, w, c| v.new_chat(w, c)))
            .on_action(cx.listener(|v, _: &OpenProject, w, c| v.pick_project(w, c)))
            .on_action(cx.listener(|v, _: &EnterPath, w, c| v.show_path(w, c)))
            .on_action(cx.listener(|v, _: &ToggleRail, w, c| {
                v.rail = !(v.rail && (!v.sidebar || w.viewport_size().width >= px(1060.)));
                if v.rail && w.viewport_size().width < px(1060.) {
                    v.sidebar = false;
                }
                c.notify();
            }))
            .on_action(cx.listener(|v, _: &ToggleSidebar, _, c| {
                v.sidebar = !v.sidebar;
                c.notify();
            }))
            .on_action(cx.listener(|v, _: &SearchSessions, w, c| v.search_sessions(w, c)))
            .on_action(|_: &Quit, _, c| c.quit())
            .when(show_side, |el| el.child(self.sidebar_view(cx)))
            .child(workspace)
            .when(show_rail, |el| el.child(self.inspector(cx)))
    }
}
