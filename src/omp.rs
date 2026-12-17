//! Oh My Pi stdio bridge. Wire reference: can1357/oh-my-pi/docs/rpc.md.
//!
//! One process owns one conversation. Only the writer touches stdin. Neither
//! waiting for OMP nor a pipe write can block the GPUI thread. We deliberately
//! stay on RPC v1 (bounded, unchunked JSONL) and consume visible text, not
//! reasoning blocks or tool-call argument deltas.
use serde_json::{Value, json};
use std::collections::HashMap;
use std::env;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
};
use std::thread;
use std::time::Duration;

const MAX_FRAME: usize = 1 << 20;
const CLOSED: &str = "Соединение с OMP закрыто.";

#[derive(Debug, PartialEq)]
pub enum Event {
    Ready,
    Model(String),
    Session(String),
    Started,
    Delta(String),
    Tool {
        id: String,
        name: String,
        detail: String,
    },
    ToolEnd {
        id: String,
        ok: bool,
        detail: String,
    },
    Question {
        id: String,
        title: String,
        options: Vec<String>,
    },
    Dismiss(String),
    Done,
    Error(String),
    Disconnected(String),
}

enum Dialog {
    Confirm,
    Select(Vec<String>),
    Input,
}

impl Dialog {
    fn response(&self, id: &str, answer: Option<&str>) -> Result<Value, String> {
        let mut frame = json!({"type": "extension_ui_response", "id": id});
        match (self, answer) {
            (_, None) => frame["cancelled"] = true.into(),
            (Self::Confirm, Some("Allow")) => frame["confirmed"] = true.into(),
            (Self::Confirm, Some("Deny")) => frame["confirmed"] = false.into(),
            (Self::Select(labels), Some(value)) if labels.iter().any(|x| x == value) => {
                frame["value"] = value.into();
            }
            (Self::Input, Some(value)) => frame["value"] = value.into(),
            _ => return Err("Ответа нет в списке вариантов OMP.".into()),
        }
        Ok(frame)
    }
}

/// Shared between the UI and the reader (for state refreshes and cancellations).
struct Wire {
    out: SyncSender<Option<Vec<u8>>>,
    next: AtomicU64,
    dialogs: Mutex<HashMap<String, Dialog>>,
    prompt: Mutex<Option<String>>,
}

impl Wire {
    fn submit(&self, frame: Value) -> Result<(), String> {
        let mut line = frame.to_string().into_bytes();
        line.push(b'\n');
        if line.len() > MAX_FRAME {
            return Err("Сообщение превышает лимит OMP (1 МиБ).".into());
        }
        self.out.try_send(Some(line)).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => "Очередь OMP заполнена. Повтори чуть позже.".into(),
            mpsc::TrySendError::Disconnected(_) => CLOSED.to_owned(),
        })
    }

    fn command(&self, mut command: Value) -> Result<(), String> {
        let id = format!("ui-{}", self.next.fetch_add(1, Ordering::Relaxed));
        command["id"] = id.clone().into();
        if command["type"] == "prompt" {
            let mut active = self.prompt.lock().unwrap();
            if active.is_some() {
                return Err("Дождись ответа или останови текущий запрос.".into());
            }
            self.submit(command)?;
            *active = Some(id);
            return Ok(());
        }
        self.submit(command)
    }

    fn answer(&self, id: &str, answer: Option<&str>) -> Result<(), String> {
        let mut dialogs = self.dialogs.lock().unwrap();
        let dialog = dialogs.get(id).ok_or("Запрос OMP больше не активен.")?;
        self.submit(dialog.response(id, answer)?)?;
        dialogs.remove(id);
        Ok(())
    }
}

pub struct Client {
    wire: Arc<Wire>,
    events: Receiver<Event>,
    child: Option<Child>,
}

impl Client {
    #[cfg(not(windows))]
    pub fn start(cwd: &Path) -> Result<Self, String> {
        Self::spawn(&executable()?, cwd, None)
    }

    #[cfg(not(windows))]
    pub fn resume(cwd: &Path, session: &Path) -> Result<Self, String> {
        if !session.is_absolute() || !session.is_file() {
            return Err("Не найден файл сессии OMP. Начни новый чат.".into());
        }
        Self::spawn(&executable()?, cwd, Some(session))
    }

    pub(super) fn spawn(bin: &Path, cwd: &Path, session: Option<&Path>) -> Result<Self, String> {
        if session.is_some_and(|p| !p.is_absolute() || !p.is_file()) {
            return Err("Не найден файл сессии OMP. Начни новый чат.".into());
        }
        if !cwd.is_dir() {
            return Err(format!("Папка проекта недоступна: {}", cwd.display()));
        }
        let mut cmd = Command::new(bin);
        // OMP's default can be yolo. Ask for writes and execution instead.
        // Explicit OMP tool policies still apply. This is not a sandbox.
        cmd.args(["--mode", "rpc", "--approval-mode", "always-ask"]);
        if let Some(path) = session {
            cmd.arg("--resume").arg(path);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Не удалось запустить OMP ({}): {e}", bin.display()))?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let (out, input) = mpsc::sync_channel::<Option<Vec<u8>>>(32);
        let (tx, events) = mpsc::sync_channel(512);
        let wire = Arc::new(Wire {
            out,
            next: AtomicU64::new(1),
            dialogs: Mutex::default(),
            prompt: Mutex::default(),
        });

        let failed = tx.clone();
        thread::spawn(move || {
            while let Ok(Some(line)) = input.recv() {
                if stdin.write_all(&line).and_then(|_| stdin.flush()).is_err() {
                    let _ = failed.send(Event::Disconnected(
                        "Не удалось отправить команду OMP.".into(),
                    ));
                    return;
                }
            }
        });

        // Drain stderr, but never forward raw logs (possibly including secrets)
        // to the transcript. Recognize the most common startup failure.
        let (hint, reason) = mpsc::channel();
        thread::spawn(move || {
            let mut prefix = Vec::new();
            let _ = stderr.by_ref().take(8192).read_to_end(&mut prefix);
            let detail = if String::from_utf8_lossy(&prefix).contains("No default model selected") {
                "Сначала настрой модель в OMP. Запусти omp и выполни /login или /model."
            } else {
                "Процесс OMP завершился. Проверь версию OMP и настройки проекта."
            };
            let _ = hint.send(detail);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        });

        let reader = wire.clone();
        thread::spawn(move || {
            let mut state = Stream::default();
            let result = read_frames(stdout, |frame| {
                for event in state.decode(frame, &reader)? {
                    tx.send(event).map_err(|_| CLOSED.to_owned())?;
                }
                Ok(())
            });
            let detail = result.err().unwrap_or_else(|| {
                reason
                    .recv_timeout(Duration::from_millis(150))
                    .unwrap_or(CLOSED)
                    .to_owned()
            });
            let _ = tx.send(Event::Disconnected(detail));
        });

        Ok(Self {
            wire,
            events,
            child: Some(child),
        })
    }

    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn prompt(&self, message: &str) -> Result<(), String> {
        if message.trim().is_empty() {
            return Err("Введи сообщение.".into());
        }
        self.wire
            .command(json!({"type":"prompt", "message":message}))
    }

    pub fn abort(&self) -> Result<(), String> {
        self.wire.command(json!({"type":"abort"}))
    }

    pub fn cycle_model(&self) -> Result<(), String> {
        self.wire.command(json!({"type":"cycle_model"}))
    }

    pub fn answer(&self, id: &str, answer: Option<&str>) -> Result<(), String> {
        self.wire.answer(id, answer)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if self.wire.prompt.lock().unwrap().is_some() {
            let _ = self.abort();
        }
        // EOF asks OMP to persist the session. Reap away from the render loop,
        // with a deadline in case of a stuck provider or modal dialog.
        let _ = self.wire.out.try_send(None);
        thread::spawn(move || {
            for _ in 0..40 {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

pub(super) fn executable() -> Result<PathBuf, String> {
    if let Some(bin) = env::var_os("OMP_BIN") {
        let path = PathBuf::from(bin);
        if path.is_absolute() && is_program(&path) {
            return Ok(path);
        }
        return Err("В OMP_BIN нужен полный путь к исполняемому файлу omp.".into());
    }
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let home = PathBuf::from(home);
        for dir in [".local/bin", ".bun/bin", ".cargo/bin", ".omp/bin"] {
            dirs.push(home.join(dir));
        }
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("omp"));
    }
    #[cfg(unix)]
    dirs.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]);
    let program = if cfg!(windows) { "omp.exe" } else { "omp" };
    dirs.into_iter()
        .map(|dir| dir.join(program))
        .find(|path| path.is_absolute() && is_program(path))
        .ok_or_else(|| "OMP не найден. Установи Oh My Pi или укажи путь в OMP_BIN.".into())
}

fn is_program(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        true
    }
}

fn read_frames(
    input: impl Read,
    mut consume: impl FnMut(Value) -> Result<(), String>,
) -> Result<(), String> {
    let mut reader = BufReader::new(input);
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take((MAX_FRAME + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| format!("Ошибка чтения OMP: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        if n > MAX_FRAME {
            return Err("Кадр OMP превысил лимит RPC v1 (1 МиБ).".into());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let frame = serde_json::from_slice::<Value>(&line)
            .map_err(|_| "OMP вернул некорректный JSON. Проверь версию и расширения.")?;
        consume(frame)?;
    }
}

#[derive(Default)]
struct Stream {
    running: bool,
    streamed: bool,
    last_model: String,
    last_session: String,
}

fn field<'a>(frame: &'a Value, key: &str) -> &'a str {
    frame[key].as_str().unwrap_or_default()
}

fn visible(content: &Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_owned();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "text")
        .map(|v| field(v, "text"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Keep tool previews small and never serialize the entire argument object.
fn preview(text: &str) -> String {
    let mut chars = text
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
    let mut out: String = chars.by_ref().take(700).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn tool_detail(frame: &Value) -> String {
    let args = &frame["args"];
    for key in [
        "path",
        "file_path",
        "file",
        "command",
        "pattern",
        "query",
        "url",
        "description",
    ] {
        if let Some(value) = args[key].as_str() {
            return preview(value);
        }
    }
    preview(field(frame, "intent"))
}

impl Stream {
    fn state(&mut self, data: &Value, out: &mut Vec<Event>) {
        let model = &data["model"];
        let id = field(model, "id");
        if !id.is_empty() && id != self.last_model {
            self.last_model = id.to_owned();
            out.push(Event::Model(id.to_owned()));
        }
        let session = field(data, "sessionFile");
        if !session.is_empty() && session != self.last_session {
            self.last_session = session.to_owned();
            out.push(Event::Session(session.to_owned()));
        }
    }

    fn finish(&mut self, wire: &Wire, out: &mut Vec<Event>) -> Result<(), String> {
        let pending = wire.prompt.lock().unwrap().take();
        if self.running || pending.is_some() {
            self.running = false;
            self.streamed = false;
            out.push(Event::Done);
            wire.command(json!({"type":"get_state"}))?;
        }
        Ok(())
    }

    fn decode(&mut self, frame: Value, wire: &Wire) -> Result<Vec<Event>, String> {
        let mut out = Vec::new();
        let msg = &frame["message"];
        let id = field(&frame, "id");
        let matches_prompt = || {
            let active = wire.prompt.lock().unwrap();
            active
                .as_deref()
                .is_some_and(|current| id.is_empty() || current == id)
        };
        match field(&frame, "type") {
            "ready" => {
                out.push(Event::Ready);
                wire.command(json!({"type":"get_state"}))?;
            }
            "response" => {
                let cmd = field(&frame, "command");
                let data = &frame["data"];
                if frame["success"] == false {
                    out.push(Event::Error(format!(
                        "OMP ({cmd}): {}",
                        preview(field(&frame, "error"))
                    )));
                    if (cmd == "prompt" && matches_prompt()) || cmd == "parse" {
                        self.finish(wire, &mut out)?;
                    }
                } else {
                    match cmd {
                        "get_state" => self.state(data, &mut out),
                        "cycle_model" if data.is_null() => {
                            out.push(Event::Error("В OMP нет другой доступной модели.".into()))
                        }
                        "cycle_model" => self.state(data, &mut out),
                        "prompt" if data["agentInvoked"] == false && matches_prompt() => {
                            self.finish(wire, &mut out)?
                        }
                        _ => {}
                    }
                }
            }
            "agent_start" => {
                if !self.running {
                    out.push(Event::Started);
                }
                self.running = true;
            }
            "message_start" if msg["role"] == "assistant" => self.streamed = false,
            "message_update" => {
                let update = &frame["assistantMessageEvent"];
                if update["type"] == "text_delta" && !field(update, "delta").is_empty() {
                    self.streamed = true;
                    out.push(Event::Delta(field(update, "delta").to_owned()));
                }
            }
            "message_end" if msg["role"] == "assistant" => {
                if !self.streamed {
                    let text = visible(&msg["content"]);
                    if !text.is_empty() {
                        out.push(Event::Delta(text));
                    }
                }
                self.streamed = false;
            }
            "command_output" if !field(&frame, "text").is_empty() => {
                out.push(Event::Delta(format!("{}\n", field(&frame, "text"))));
            }
            "tool_execution_start" => out.push(Event::Tool {
                id: field(&frame, "toolCallId").to_owned(),
                name: field(&frame, "toolName").to_owned(),
                detail: tool_detail(&frame),
            }),
            "tool_execution_end" => {
                let result = &frame["result"];
                let text = if let Some(text) = result.as_str() {
                    text.to_owned()
                } else {
                    visible(&result["content"])
                };
                out.push(Event::ToolEnd {
                    id: field(&frame, "toolCallId").to_owned(),
                    ok: frame["isError"] != true && result["isError"] != true,
                    detail: preview(&text),
                });
            }
            "extension_ui_request" => dialog(&frame, wire, &mut out)?,
            "agent_end" if frame["isTerminal"] != false && frame["yielded"] != false => {
                // Older OMP versions end here. Modern versions send a later
                // prompt_result too; matching ids prevent a stale completion
                // closing a user's next request.
                if let Some(last) = frame["messages"].as_array().and_then(|a| a.last())
                    && last["stopReason"] == "error"
                {
                    out.push(Event::Error(preview(
                        last["errorMessage"]
                            .as_str()
                            .unwrap_or("Ошибка провайдера OMP."),
                    )));
                }
                self.finish(wire, &mut out)?;
            }
            "prompt_result" if matches_prompt() => {
                if frame["status"] == "error" {
                    out.push(Event::Error(preview(
                        frame["error"]["message"]
                            .as_str()
                            .unwrap_or("Ошибка запроса OMP."),
                    )));
                }
                if frame["sessionSettled"] != false || !self.running {
                    self.finish(wire, &mut out)?;
                }
            }
            "session_settled" if self.running => self.finish(wire, &mut out)?,
            "notice" if frame["level"] == "error" => {
                out.push(Event::Error(preview(field(&frame, "message"))))
            }
            "extension_error" | "rpc_frame_error" | "error" => {
                let detail = frame["error"]
                    .as_str()
                    .or_else(|| msg.as_str())
                    .unwrap_or("Ошибка RPC или расширения OMP.");
                out.push(Event::Error(preview(detail)));
            }
            _ => {}
        }
        Ok(out)
    }
}

fn dialog(frame: &Value, wire: &Wire, out: &mut Vec<Event>) -> Result<(), String> {
    let id = field(frame, "id");
    let mut title = field(frame, "title").to_owned();
    let (kind, options) = match field(frame, "method") {
        "cancel" => {
            let key = field(frame, "targetId");
            if wire.dialogs.lock().unwrap().remove(key).is_some() {
                out.push(Event::Dismiss(key.to_owned()));
            }
            return Ok(());
        }
        "notify" => {
            if frame["notifyType"] == "error" {
                out.push(Event::Error(preview(field(frame, "message"))));
            }
            return Ok(());
        }
        "confirm" => {
            if !field(frame, "message").is_empty() {
                title.push('\n');
                title.push_str(field(frame, "message"));
            }
            (Dialog::Confirm, vec!["Allow".into(), "Deny".into()])
        }
        "select"
            if frame["options"]
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_string)) =>
        {
            let labels: Vec<String> = frame["options"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            (Dialog::Select(labels.clone()), labels)
        }
        "input" | "editor" if frame["secret"] != true => (Dialog::Input, Vec::new()),
        // No secret entry, HTML renderer or multi-question view. Never send
        // a guessed value or timedOut:true, which can accept form defaults.
        "input" | "editor" | "form" | "ask" | "select" => {
            wire.submit(json!({"type":"extension_ui_response", "id":id, "cancelled":true}))?;
            out.push(Event::Error(
                "Неподдерживаемый запрос OMP отменён: нужна форма или защищённый ввод.".into(),
            ));
            return Ok(());
        }
        _ => return Ok(()),
    };
    if id.is_empty() || title.trim().is_empty() {
        wire.submit(json!({"type":"extension_ui_response", "id":id, "cancelled":true}))?;
        out.push(Event::Error("Отменён неполный запрос OMP.".into()));
        return Ok(());
    }
    wire.dialogs.lock().unwrap().insert(id.to_owned(), kind);
    out.push(Event::Question {
        id: id.to_owned(),
        title,
        options,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    type Frames = Receiver<Option<Vec<u8>>>;

    fn stub() -> (Stream, Wire, Frames) {
        let (out, rx) = mpsc::sync_channel(32);
        (
            Stream::default(),
            Wire {
                out,
                next: AtomicU64::new(1),
                dialogs: Mutex::default(),
                prompt: Mutex::default(),
            },
            rx,
        )
    }

    fn take(rx: &Frames) -> Value {
        let bytes = rx.try_recv().unwrap().unwrap();
        assert_eq!(bytes.iter().filter(|&&b| b == b'\n').count(), 1);
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn handshake_session_and_model() {
        let (mut state, wire, rx) = stub();
        assert_eq!(
            state.decode(json!({"type":"ready"}), &wire).unwrap(),
            [Event::Ready]
        );
        let request = take(&rx);
        assert_eq!(request["type"], "get_state");
        let reply = json!({"type":"response", "command":"get_state", "id":request["id"],
            "success":true,"data":{"model":{"id":"a"},"sessionFile":"/tmp/тест 1.jsonl"}});
        assert_eq!(
            state.decode(reply.clone(), &wire).unwrap(),
            [
                Event::Model("a".into()),
                Event::Session("/tmp/тест 1.jsonl".into())
            ]
        );
        assert!(state.decode(reply, &wire).unwrap().is_empty());
        let next = json!({"type":"response","command":"cycle_model",
            "success":true,"data":{"model":{"id":"b"}}});
        assert_eq!(
            state.decode(next, &wire).unwrap(),
            [Event::Model("b".into())]
        );
    }

    #[test]
    fn visible_delta_only_no_echo_or_duplicate_final() {
        let (mut state, wire, _) = stub();
        let mut events = Vec::new();
        for frame in [
            json!({"type":"message_end","message":{"role":"user","content":"echo"}}),
            json!({"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","delta":"internal"}}),
            json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Привет"}}),
            json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Привет"}]}}),
            json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"thinking","thinking":"internal"},{"type":"text","text":"!"}]}}),
        ] {
            events.extend(state.decode(frame, &wire).unwrap());
        }
        assert_eq!(
            events,
            [Event::Delta("Привет".into()), Event::Delta("!".into())]
        );
    }

    #[test]
    fn old_result_never_clears_the_next_prompt_or_retry() {
        let (mut state, wire, rx) = stub();
        let prompt = json!({"type":"prompt","message":"Две\nстроки"});
        wire.command(prompt.clone()).unwrap();
        let first = take(&rx);
        assert_eq!(first["message"], prompt["message"]);
        assert!(wire.command(prompt.clone()).is_err());
        state.decode(json!({"type":"agent_start"}), &wire).unwrap();
        assert!(
            state
                .decode(
                    json!({"type":"agent_end","isTerminal":false,"yielded":false}),
                    &wire
                )
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            state
                .decode(json!({"type":"agent_end","isTerminal":true}), &wire)
                .unwrap(),
            [Event::Done]
        );
        assert_eq!(take(&rx)["type"], "get_state");
        wire.command(prompt.clone()).unwrap();
        let second = take(&rx);
        assert_ne!(first["id"], second["id"]);
        assert!(
            state
                .decode(
                    json!({"type":"prompt_result","id":first["id"],"sessionSettled":true}),
                    &wire
                )
                .unwrap()
                .is_empty()
        );
        assert!(wire.command(prompt).is_err());
        assert_eq!(
            state
                .decode(
                    json!({"type":"response","command":"prompt","success":true,
            "id":second["id"],"data":{"agentInvoked":false}}),
                    &wire
                )
                .unwrap(),
            [Event::Done]
        );
    }

    #[test]
    fn approval_needs_an_explicit_valid_choice_and_cannot_be_replayed() {
        let (mut state, wire, rx) = stub();
        let select = json!({"type":"extension_ui_request","method":"select","id":"7",
            "title":"Write docs?","approval":true,"options":["Allow once","Deny"]});
        let events = state.decode(select, &wire).unwrap();
        assert!(
            matches!(&events[..], [Event::Question{title,options,..}] if title=="Write docs?" && options.len()==2)
        );
        assert!(wire.answer("7", Some("Allow")).is_err());
        assert!(rx.try_recv().is_err());
        wire.answer("7", Some("Deny")).unwrap();
        assert_eq!(
            take(&rx),
            json!({"type":"extension_ui_response","id":"7","value":"Deny"})
        );
        assert!(wire.answer("7", Some("Allow once")).is_err());
        let confirm = json!({"type":"extension_ui_request","method":"confirm","id":"8","title":"OK?","message":"Continue?"});
        state.decode(confirm.clone(), &wire).unwrap();
        wire.answer("8", Some("Deny")).unwrap();
        assert_eq!(take(&rx)["confirmed"], false);
        state.decode(confirm, &wire).unwrap();
        wire.answer("8", Some("Allow")).unwrap();
        assert_eq!(take(&rx)["confirmed"], true);
    }

    #[test]
    fn unsupported_dialogs_fail_closed_and_expired_answers_are_ignored() {
        let (mut state, wire, rx) = stub();
        for method in ["input", "form", "ask"] {
            let frame =
                json!({"type":"extension_ui_request","id":method,"method":method,"secret":true});
            assert!(matches!(
                &state.decode(frame, &wire).unwrap()[..],
                [Event::Error(_)]
            ));
            assert_eq!(
                take(&rx),
                json!({"type":"extension_ui_response","id":method,"cancelled":true})
            );
        }
        state
            .decode(
                json!({"type":"extension_ui_request","id":"q","method":"input","title":"Name?"}),
                &wire,
            )
            .unwrap();
        let cancel = json!({"type":"extension_ui_request","method":"cancel","targetId":"q"});
        assert_eq!(
            state.decode(cancel, &wire).unwrap(),
            [Event::Dismiss("q".into())]
        );
        assert!(wire.answer("q", Some("late")).is_err());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn tools_keep_ids_and_bound_unicode_previews() {
        let (mut state, wire, _) = stub();
        let begin = json!({"type":"tool_execution_start","toolCallId":"a","toolName":"read","args":{"path":"файл.md","token":"ignored"}});
        assert_eq!(
            state.decode(begin, &wire).unwrap(),
            [Event::Tool {
                id: "a".into(),
                name: "read".into(),
                detail: "файл.md".into()
            }]
        );
        let end = json!({"type":"tool_execution_end","toolCallId":"a","result":{"content":[{"type":"text","text":"я".repeat(900)}]},"isError":true});
        assert_eq!(
            state.decode(end, &wire).unwrap(),
            [Event::ToolEnd {
                id: "a".into(),
                ok: false,
                detail: format!("{}…", "я".repeat(700))
            }]
        );
    }

    #[test]
    fn jsonl_limits_and_blank_lines() {
        let mut count = 0;
        read_frames(Cursor::new(b"\n{\"type\":\"ready\"}\r\n\n"), |x| {
            assert_eq!(x["type"], "ready");
            count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 1);
        assert!(read_frames(Cursor::new(vec![b' '; MAX_FRAME + 1]), |_| Ok(())).is_err());
        assert!(read_frames(Cursor::new(b"not-json\n"), |_| Ok(())).is_err());
        let (_, wire, rx) = stub();
        assert!(
            wire.command(json!({"type":"prompt","message":"z".repeat(MAX_FRAME)}))
                .is_err()
        );
        assert!(rx.try_recv().is_err());
        assert!(
            wire.command(json!({"type":"prompt","message":"small"}))
                .is_ok()
        );
    }
}
