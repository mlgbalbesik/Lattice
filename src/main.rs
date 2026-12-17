#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! Lattice: a GPUI front end. All agent work is delegated to the user's local OMP
//! RPC process, never to a terminal emulator or to a third-party web service.
#[cfg(windows)]
mod bootstrap;
#[cfg(windows)]
mod download;
mod omp;
mod sessions;
mod transcript;
mod ui;
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{self, InputState},
};
use gpui_component_assets::Assets;
use omp::{Client, Event};
use sessions::{Item, Session};
use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::env;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

actions!(
    lattice,
    [
        NewChat,
        OpenProject,
        EnterPath,
        ToggleRail,
        Quit,
        ToggleSidebar,
        SearchSessions
    ]
);

struct Art;
impl AssetSource for Art {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "lattice.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("lattice.svg"))));
        }
        Assets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Assets.list(path)
    }
}

struct Question {
    id: String,
    title: String,
    options: Vec<String>,
}

#[derive(Default)]
struct Run {
    client: Option<Client>,
    ready: bool,
    model: String,
    busy: bool,
    stopping: bool,
    questions: VecDeque<Question>,
    since: Option<Instant>,
}

struct Lattice {
    #[cfg(windows)]
    runtime: bootstrap::Runtime,
    session: Session,
    recent: Vec<Session>,
    cache: Option<PathBuf>,
    run: Run,
    demo: bool,
    anchor: FocusHandle,
    composer: Entity<InputState>,
    path_input: Entity<InputState>,
    search: Entity<InputState>,
    answer: Entity<InputState>,
    ask_path: bool,
    searching: bool,
    sidebar: bool,
    rail: bool,
    expanded: HashSet<usize>,
    scroll: ScrollHandle,
    error: Option<String>,
    toast: Option<(String, Instant)>,
}

impl Lattice {
    fn new(
        project: Option<PathBuf>,
        demo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(2, 7)
                .placeholder("Опиши задачу или задай вопрос…")
        });
        let path_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Путь к папке проекта"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск по чатам"));
        let answer = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(1, 4)
                .placeholder("Ответ для Oh My Pi…")
        });
        for field in [&search, &composer] {
            cx.subscribe(field, |_, _, _: &input::InputEvent, cx| cx.notify())
                .detach();
        }
        let cache = if demo {
            None
        } else {
            sessions::cache_location()
        };
        let (session, recent) = if demo {
            sessions::demo()
        } else {
            (
                Session::default(),
                cache.as_deref().map(sessions::load).unwrap_or_default(),
            )
        };
        let mut this = Self {
            #[cfg(windows)]
            runtime: bootstrap::Runtime::for_launch(demo),
            session,
            recent,
            cache,
            demo,
            run: Run::default(),
            anchor: cx.focus_handle(),
            composer,
            path_input,
            search,
            answer,
            ask_path: false,
            searching: false,
            sidebar: true,
            rail: true,
            expanded: HashSet::new(),
            scroll: ScrollHandle::new(),
            error: None,
            toast: None,
        };
        this.anchor.focus(window);
        if let Some(path) = project.filter(|_| !demo) {
            this.open_path(path, window, cx);
        } else if !demo {
            this.path_input.read(cx).focus_handle(cx).focus(window);
        }
        // Drain in small batches on the GUI thread. No per-token waits, blocking
        // reads or busy loops; idle clients back off automatically.
        cx.spawn_in(window, async move |view, win| {
            let mut wait = 40;
            loop {
                Timer::after(Duration::from_millis(wait)).await;
                let Ok(delay) = view.update_in(win, |view, window, cx| view.pump(window, cx))
                else {
                    break;
                };
                wait = delay;
            }
        })
        .detach();
        this
    }

    fn has_project(&self) -> bool {
        !self.session.project.as_os_str().is_empty()
    }
    fn idle(&self) -> bool {
        !self.run.busy && self.run.questions.is_empty()
    }

    fn flash(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some((text.into(), Instant::now()));
        cx.notify();
    }
    fn fail(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.error = Some(text.into());
        cx.notify();
    }

    fn save(&mut self) {
        if let Some(path) = &self.cache {
            if let Err(e) = sessions::save(path, &self.session, &self.recent) {
                self.error = Some(format!("Не удалось сохранить историю: {e}"));
            }
        }
    }

    fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) -> u64 {
        #[cfg(windows)]
        self.poll_setup(window, cx);
        let mut dirty = false;
        let mut save = false;
        let mut follow = false;
        let near_bottom = self.scroll.max_offset().height + self.scroll.offset().y < px(60.);
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(3))
        {
            self.toast = None;
            dirty = true;
        }
        for _ in 0..256 {
            let Some(event) = self.run.client.as_mut().and_then(|c| c.poll()) else {
                break;
            };
            dirty = true;
            match event {
                Event::Ready => {
                    self.run.ready = true;
                    self.run.since = None;
                }
                Event::Model(name) => self.run.model = name,
                Event::Session(path) => {
                    if !path.trim().is_empty() {
                        self.session.path = Some(path);
                        save = !self.session.items.is_empty() || save;
                    }
                }
                Event::Started => {
                    self.run.busy = true;
                }
                Event::Delta(text) => {
                    self.session.delta(text);
                    follow = true;
                }
                Event::Tool { id, name, detail } => {
                    self.session.items.push(Item::Tool {
                        id,
                        name,
                        input: detail,
                        output: String::new(),
                        ok: None,
                    });
                    follow = true;
                }
                Event::ToolEnd { id, ok, detail } => {
                    self.session.complete_tool(&id, ok, detail);
                    follow = true;
                }
                Event::Question { id, title, options } => {
                    if self.run.questions.is_empty() {
                        self.answer.update(cx, |input, cx| {
                            input.set_value("", window, cx);
                            if options.is_empty() {
                                input.focus(window, cx);
                            }
                        });
                    }
                    self.run
                        .questions
                        .push_back(Question { id, title, options });
                    self.focus_current(window, cx);
                }
                Event::Dismiss(id) => {
                    if self.run.questions.front().is_some_and(|q| q.id == id) {
                        self.answer
                            .update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    self.run.questions.retain(|q| q.id != id);
                    self.focus_current(window, cx);
                }
                Event::Done => {
                    if self.run.stopping {
                        self.session
                            .items
                            .push(Item::Notice("Задача остановлена".into()));
                    }
                    self.run.busy = false;
                    self.run.stopping = false;
                    self.run.since = None;
                    let focus = !self.run.questions.is_empty();
                    self.run.questions.clear();
                    if focus {
                        self.focus_current(window, cx);
                    }
                    self.session.finish_tools();
                    self.answer
                        .update(cx, |field, cx| field.set_value("", window, cx));
                    save = true;
                    follow = true;
                }
                Event::Error(text) => self.error = Some(text),
                Event::Disconnected(reason) => {
                    self.run = Run::default();
                    self.error = Some(reason);
                    self.session.finish_tools();
                    save = true;
                    break;
                }
            }
        }
        if self
            .run
            .since
            .is_some_and(|t| t.elapsed() > Duration::from_secs(20))
            && !self.run.ready
        {
            self.run = Run::default();
            self.error =
                Some("Oh My Pi не ответил за 20 секунд. Проверь установку и запусти снова.".into());
            dirty = true;
        }
        if self.run.stopping
            && self
                .run
                .since
                .is_some_and(|t| t.elapsed() > Duration::from_secs(8))
        {
            self.run = Run::default();
            self.error = Some(
                "OMP не подтвердил остановку. Соединение закрыто, проверь состояние проекта."
                    .into(),
            );
            self.session.finish_tools();
            dirty = true;
            save = true;
        }
        if follow && near_bottom {
            self.scroll.scroll_to_bottom();
        }
        if save {
            self.save();
        }
        if dirty {
            cx.notify();
        }
        if self.run.busy {
            32
        } else if self.run.client.is_some() && !self.run.ready {
            55
        } else {
            200
        }
    }

    fn focus_current(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.demo && !self.ask_path
            || self
                .run
                .questions
                .front()
                .is_some_and(|q| !q.options.is_empty())
        {
            self.anchor.focus(window);
            return;
        }
        let target = if self.ask_path || !self.has_project() {
            &self.path_input
        } else if self
            .run
            .questions
            .front()
            .is_some_and(|q| q.options.is_empty())
        {
            &self.answer
        } else {
            &self.composer
        };
        target.read(cx).focus_handle(cx).focus(window);
    }

    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.demo || !self.idle() || !self.has_project() {
            return;
        }
        self.run = Run::default();
        self.error = None;
        self.ask_path = false;
        self.focus_current(window, cx);
        #[cfg(windows)]
        let result = {
            let Some(exe) = self.runtime.exe.as_deref() else {
                self.prepare_omp(cx);
                return;
            };
            if self.session.path.is_none() && !self.session.items.is_empty() {
                Err("У этого чата нет файла сессии OMP. Открой новый чат.".into())
            } else {
                Client::spawn(
                    exe,
                    &self.session.project,
                    self.session.path.as_deref().map(Path::new),
                )
            }
        };
        #[cfg(not(windows))]
        let result = if let Some(path) = self.session.path.as_deref() {
            Client::resume(&self.session.project, Path::new(path))
        } else if !self.session.items.is_empty() {
            Err("У этого чата нет файла сессии OMP. История доступна для чтения. Чтобы продолжить, создай новый чат.".into())
        } else {
            Client::start(&self.session.project)
        };
        match result {
            Ok(client) => {
                self.run.client = Some(client);
                self.run.since = Some(Instant::now());
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn begin_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_project() {
            return;
        }
        (self.session, self.recent) = sessions::demo();
        self.demo = true;
        self.cache = None;
        self.ask_path = false;
        self.searching = false;
        self.error = None;
        self.expanded.clear();
        self.anchor.focus(window);
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn escape_demo(&mut self) {
        if !self.demo {
            return;
        }
        self.demo = false;
        self.session = Session::default();
        self.cache = sessions::cache_location();
        self.recent = self
            .cache
            .as_deref()
            .map(sessions::load)
            .unwrap_or_default();
        self.run = Run::default();
        self.error = None;
        self.expanded.clear();
    }

    fn switch_to(&mut self, next: Session, window: &mut Window, cx: &mut Context<Self>) {
        self.session.draft = self.composer.read(cx).value().to_string();
        let past = std::mem::replace(&mut self.session, next);
        if !past.items.is_empty() {
            self.recent.insert(0, past);
            self.recent.truncate(sessions::RECENT);
        }
        self.run = Run::default();
        self.searching = false;
        self.ask_path = false;
        self.toast = None;
        self.expanded.clear();
        self.scroll = ScrollHandle::new();
        self.scroll.scroll_to_bottom();
        self.composer.update(cx, |input, cx| {
            input.set_value("", window, cx);
            if !self.session.draft.is_empty() {
                input.insert(self.session.draft.clone(), window, cx);
            }
        });
        if !self.demo {
            self.save();
            self.connect(window, cx);
        }
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            self.flash("Сначала останови текущую задачу", cx);
            return;
        }
        match path.canonicalize() {
            Ok(project) if project.is_dir() => {
                self.escape_demo();
                self.switch_to(
                    Session {
                        project,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            }
            _ => self.fail(
                "Папка не найдена. Проверь путь или выбери другой проект.",
                cx,
            ),
        }
    }

    fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            self.flash("Сначала останови текущую задачу", cx);
            return;
        }
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Открыть проект".into()),
        });
        cx.spawn_in(window, async move |this, win| {
            let response = result.await;
            let _ = this.update_in(win, move |this, window, cx| match response {
                Ok(Ok(Some(mut paths))) => {
                    if let Some(path) = paths.pop() {
                        this.open_path(path, window, cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    this.show_path(window, cx);
                    this.fail("Диалог выбора недоступен. Вставь путь к папке проекта.", cx);
                }
            });
        })
        .detach();
    }

    fn show_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            self.flash("Сначала останови текущую задачу", cx);
            return;
        }
        self.ask_path = true;
        self.path_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    fn typed_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entered = self.path_input.read(cx).value();
        let entered = entered.trim();
        if entered.is_empty() {
            self.pick_project(window, cx);
            return;
        }
        let path = if let (Some(s), Some(home)) = (entered.strip_prefix("~/"), env::var_os("HOME"))
        {
            PathBuf::from(home).join(s)
        } else {
            PathBuf::from(entered)
        };
        self.open_path(path, window, cx);
    }

    fn open_recent(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            self.flash("Сначала останови текущую задачу", cx);
            return;
        }
        if n >= self.recent.len() {
            return;
        }
        let session = self.recent.remove(n);
        self.switch_to(session, window, cx);
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            self.flash("Сначала останови текущую задачу", cx);
            return;
        }
        if self.demo || !self.has_project() {
            self.pick_project(window, cx);
            return;
        }
        self.switch_to(
            Session {
                project: self.session.project.clone(),
                ..Default::default()
            },
            window,
            cx,
        );
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.demo || !self.idle() || !self.run.ready {
            return;
        }
        let text = self.composer.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(client) = self.run.client.as_mut() else {
            return;
        };
        match client.prompt(&text) {
            Err(e) => self.fail(e, cx),
            Ok(()) => {
                self.session.items.push(Item::User(text));
                self.composer.update(cx, |field, cx| {
                    field.set_value("", window, cx);
                    field.focus(window, cx);
                });
                self.session.draft.clear();
                self.error = None;
                self.run.busy = true;
                self.scroll.scroll_to_bottom();
                cx.notify();
            }
        }
    }

    fn respond(&mut self, reply: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.run.questions.front() else {
            return;
        };
        let Some(c) = self.run.client.as_mut() else {
            return;
        };
        if let Err(err) = c.answer(&q.id, reply) {
            self.fail(err, cx);
            return;
        }
        self.run.questions.pop_front();
        self.answer
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.focus_current(window, cx);
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.run.busy || self.run.stopping {
            return;
        }
        let Some(client) = self.run.client.as_mut() else {
            return;
        };
        match client.abort() {
            Ok(()) => {
                self.run.stopping = true;
                self.run.since = Some(Instant::now());
                cx.notify();
            }
            Err(err) => self.fail(err, cx),
        }
    }
    fn cycle(&mut self, cx: &mut Context<Self>) {
        if !self.run.ready || !self.idle() {
            return;
        }
        if let Some(client) = self.run.client.as_mut() {
            if let Err(err) = client.cycle_model() {
                self.fail(err, cx);
            }
        }
    }
    fn search_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar = true;
        self.searching = !self.searching;
        if self.searching {
            self.search.update(cx, |field, cx| {
                field.set_value("", window, cx);
                field.focus(window, cx);
            });
        } else {
            self.focus_current(window, cx);
        }
        cx.notify();
    }

    fn on_enter(&mut self, e: &input::Enter, window: &mut Window, cx: &mut Context<Self>) {
        if e.secondary {
            return;
        }
        cx.stop_propagation();
        if self.path_input.read(cx).focus_handle(cx).is_focused(window) {
            self.typed_path(window, cx);
        } else if self.search.read(cx).focus_handle(cx).is_focused(window) {
            let query = self.search.read(cx).value().to_lowercase();
            if let Some(index) = self
                .recent
                .iter()
                .position(|s| s.title().to_lowercase().contains(&query))
            {
                self.open_recent(index, window, cx);
            }
        } else if self.answer.read(cx).focus_handle(cx).is_focused(window) {
            self.submit_answer(window, cx);
        } else {
            self.send(window, cx);
        }
    }
    fn submit_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .run
            .questions
            .front()
            .is_some_and(|q| q.options.is_empty())
        {
            let reply = self.answer.read(cx).value();
            self.respond(Some(&reply), window, cx);
        }
    }
    fn escape(&mut self, _: &input::Escape, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.searching {
            self.search_sessions(window, cx);
        } else if self.ask_path {
            self.ask_path = false;
            self.focus_current(window, cx);
        } else if !self.run.questions.is_empty() {
            self.respond(None, window, cx);
        } else if self.run.busy {
            self.stop(cx);
        } else {
            self.error = None;
        }
        cx.notify();
    }
}

#[cfg(windows)]
fn show_startup_error(message: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            title: *const u16,
            flags: u32,
        ) -> i32;
    }
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    let caption: Vec<_> = "Lattice · Ошибка открытия окна"
        .encode_utf16()
        .chain([0])
        .collect();
    // Synchronous Win32 call; both NUL-terminated buffers outlive the call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
    }
}

fn main() {
    #[cfg(windows)]
    {
        let original = std::panic::take_hook();
        let main_thread = std::thread::current().id();
        std::panic::set_hook(Box::new(move |info| {
            original(info);
            if main_thread == std::thread::current().id() {
                show_startup_error(
                    "Не удалось продолжить работу Lattice. Если это произошло при запуске, проверь обновления Windows и поддержку Direct3D 11 драйвером видеокарты.",
                );
            }
        }));
    }
    let mut args = env::args_os().skip(1);
    let arg = args.next();
    if arg.as_deref().is_some_and(|s| s == "--help" || s == "-h") || args.next().is_some() {
        println!(
            "Lattice · Oh My Pi\n  lattice [PROJECT_DIRECTORY]\n  lattice --demo\nEnvironment: OMP_BIN, LATTICE_PRIVATE=1"
        );
        return;
    }
    #[cfg(target_os = "linux")]
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .all(|key| env::var_os(key).is_none_or(|value| value.is_empty()))
    {
        eprintln!(
            "Lattice: запусти приложение на рабочем столе Linux с X11 или Wayland. Графический дисплей не найден."
        );
        std::process::exit(1);
    }
    let demo = arg.as_deref().is_some_and(|s| s == "--demo");
    let project = arg.map(PathBuf::from);
    Application::new().with_assets(Art).run(move |cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        theme.colors.background = rgb(0x17191d).into();
        theme.colors.foreground = rgb(0xeceef1).into();
        theme.colors.muted_foreground = rgb(0x949ba6).into();
        theme.colors.caret = rgb(0x88e4c4).into();
        cx.bind_keys([
            KeyBinding::new(
                "shift-enter",
                input::Enter { secondary: true },
                Some("Input"),
            ),
            KeyBinding::new("escape", input::Escape, Some("Lattice")),
            KeyBinding::new("secondary-n", NewChat, None),
            KeyBinding::new("secondary-o", OpenProject, None),
            KeyBinding::new("secondary-l", EnterPath, None),
            KeyBinding::new("secondary-b", ToggleSidebar, None),
            KeyBinding::new("secondary-j", ToggleRail, None),
            KeyBinding::new("secondary-k", SearchSessions, None),
            KeyBinding::new("secondary-q", Quit, None),
            KeyBinding::new("secondary-w", Quit, None),
        ]);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let window_size = cx
            .primary_display()
            .map(|d| {
                let viewport = d.bounds().size;
                size(
                    (viewport.width - px(64.)).clamp(px(760.), px(1320.)),
                    (viewport.height - px(96.)).clamp(px(560.), px(860.)),
                )
            })
            .unwrap_or(size(px(1150.), px(720.)));
        let bounds = Bounds::centered(None, window_size, cx);
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(760.), px(560.))),
                app_id: Some("dev.lattice.omp".into()),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Lattice · Oh My Pi");
                let view = cx.new(|cx| Lattice::new(project, demo, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        if let Err(e) = result {
            #[cfg(windows)]
            show_startup_error(&format!("Не удалось открыть окно Lattice: {e:#}"));
            eprintln!("Lattice: {e:#}");
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
}
