//! Small, user-private, bounded cache. The authoritative conversation is OMP's.
//! Never cache pending permissions, free-text answers, credentials or tool payloads.
use serde::{Deserialize, Serialize};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub const RECENT: usize = 24;
const MAX_FILE: u64 = 6 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub project: PathBuf,
    pub path: Option<String>,
    pub items: Vec<Item>,
    #[serde(skip)]
    pub draft: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Item {
    User(String),
    Assistant(String),
    Notice(String),
    Tool {
        id: String,
        name: String,
        #[serde(skip)]
        input: String,
        #[serde(skip)]
        output: String,
        ok: Option<bool>,
    },
}

pub fn label(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.chars();
    let mut short: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

impl Session {
    pub fn title(&self) -> String {
        self.items
            .iter()
            .find_map(|i| match i {
                Item::User(s) => {
                    let first_line = s.lines().next().unwrap_or(s);
                    let head = first_line
                        .split_inclusive(['?', '!'])
                        .next()
                        .unwrap_or(first_line);
                    Some(label(if head.chars().count() > 10 { head } else { s }, 64))
                }
                _ => None,
            })
            .unwrap_or_else(|| "Новый чат".to_string())
    }

    pub fn folder(&self) -> String {
        self.project
            .file_name()
            .unwrap_or(self.project.as_os_str())
            .to_string_lossy()
            .to_string()
    }

    pub fn delta(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        if let Some(Item::Assistant(s)) = self.items.last_mut() {
            s.push_str(&text)
        } else {
            self.items.push(Item::Assistant(text))
        }
    }

    pub fn finish_tools(&mut self) {
        for item in &mut self.items {
            if let Item::Tool { ok, .. } = item {
                if ok.is_none() {
                    *ok = Some(false);
                }
            }
        }
    }

    pub fn complete_tool(&mut self, key: &str, success: bool, result: String) {
        for item in self.items.iter_mut().rev() {
            if let Item::Tool { id, ok, output, .. } = item {
                if id == key {
                    *ok = Some(success);
                    *output = result;
                    return;
                }
            }
        }
    }
}

pub fn cache_location() -> Option<PathBuf> {
    if env::var_os("LATTICE_PRIVATE").is_some() {
        return None;
    }
    let base = if cfg!(target_os = "windows") {
        PathBuf::from(env::var_os("LOCALAPPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(env::var_os("HOME")?).join("Library/Application Support")
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")))?
    };
    base.is_absolute()
        .then(|| base.join("lattice").join("recent.json"))
}

pub fn load(path: &Path) -> Vec<Session> {
    let mut buf = vec![];
    if fs::File::open(path)
        .and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut buf))
        .is_err()
        || buf.len() as u64 > MAX_FILE
    {
        return Vec::new();
    }
    let mut sessions: Vec<Session> = serde_json::from_slice(&buf).unwrap_or_default();
    sessions.truncate(RECENT);
    sessions.retain(|s| s.project.is_absolute() && !s.items.is_empty());
    for s in &mut sessions {
        s.finish_tools();
    }
    sessions
}

pub fn save(path: &Path, active: &Session, recent: &[Session]) -> io::Result<()> {
    let mut data = Vec::new();
    data.push(b'[');
    for s in std::iter::once(active)
        .chain(recent)
        .filter(|s| !s.items.is_empty())
        .take(RECENT)
    {
        let session = serde_json::to_vec(s)?;
        if data.len() + session.len() + 2 > MAX_FILE as usize {
            break;
        }
        if data.len() > 1 {
            data.push(b',');
        }
        data.extend(session);
    }
    data.push(b']');
    let parent = path.parent().expect("cache path always has a parent");
    let mut dir = fs::DirBuilder::new();
    dir.recursive(true);
    let mut opts = OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        dir.mode(0o700);
        opts.mode(0o600);
    }
    dir.create(parent)?;
    let tmp = parent.join(format!(".recent-{}.tmp", std::process::id()));
    let mut file = opts.open(&tmp)?;
    let result = file.write_all(&data).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn demo() -> (Session, Vec<Session>) {
    let project = PathBuf::from("atlas-web");
    let tool = |name: &str, input: &str, output: &str| Item::Tool {
        id: name.into(),
        name: name.into(),
        input: input.into(),
        output: output.into(),
        ok: Some(true),
    };
    let active = Session {
        project: project.clone(),
        items: vec![
            Item::User("Почему мигает фон? Исправь смену темы и проверь тесты.".into()),
            Item::Assistant("Нашёл причину в `ThemeProvider`: первая отрисовка всегда использовала светлую тему, а сохранённая настройка применялась позже.".into()),
            tool("read","src/ui/ThemeProvider.tsx","const [theme, setTheme] = useState('light');"),
            tool("edit","src/ui/ThemeProvider.tsx","- useState('light')\n+ useState(readTheme)"),
            tool("bash","pnpm test theme","8 passed · 0 failed"),
            Item::Assistant("Теперь тема читается **до первой отрисовки**. Вместо отдельного эффекта состояние получает начальное значение сразу:\n\n```tsx\nconst [theme, setTheme] = useState(readTheme);\n```\n\nВсе **8 тестов** прошли, включая запуск с тёмной темой.".into())
        ],
        ..Default::default()
    };
    let recent = [
        (
            "Фильтры поиска",
            "Фильтры собраны в одном компоненте `SearchFilters`.",
        ),
        (
            "Проверить сборку",
            "Для локальной проверки сборки используй `pnpm build`.",
        ),
        (
            "Карта компонентов",
            "Точки входа находятся в `src/app`, общие компоненты в `src/ui`.",
        ),
    ]
    .into_iter()
    .map(|(prompt, reply)| Session {
        project: project.clone(),
        items: vec![Item::User(prompt.into()), Item::Assistant(reply.into())],
        ..Default::default()
    })
    .collect();
    (active, recent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn russian_and_emoji_titles() {
        assert_eq!(label("Привет\n  🌲, мир", 8), "Привет 🌲…");
    }
    #[test]
    fn stream_is_split_by_tool_events() {
        let mut s = Session::default();
        s.delta("О".into());
        s.delta("к".into());
        s.items.push(Item::Tool {
            id: "1".into(),
            name: "edit".into(),
            input: "do-not-log".into(),
            output: String::new(),
            ok: None,
        });
        s.complete_tool("1", true, "private-data".into());
        s.delta("!".into());
        assert_eq!(s.items.len(), 3);
        assert!(matches!(&s.items[0],Item::Assistant(t) if t == "Ок"));
        assert!(matches!(&s.items[1], Item::Tool { ok: Some(true), .. }));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("private-data") && !json.contains("do-not-log"));
    }
}
