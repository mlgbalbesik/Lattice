//! Windows first-run state. No network activity for --demo, no automatic
//! sign-in, no shell. A trusted project is only opened after user selection.
use super::*;
use std::sync::mpsc::{self, Receiver};

enum Notice {
    Progress(String),
    Finish(Result<PathBuf, String>),
}

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) exe: Option<PathBuf>,
    pub(super) status: Option<String>,
    rx: Option<Receiver<Notice>>,
}

fn local_data() -> Result<PathBuf, String> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| "Переменная LocalAppData недоступна.".into())
}

impl Runtime {
    pub(super) fn for_launch(demo: bool) -> Self {
        let mut runtime = Self::default();
        if !demo {
            runtime.start();
        }
        runtime
    }
    pub(super) fn start(&mut self) {
        if self.rx.is_some() || self.exe.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.status = Some("Ищу установленный Oh My Pi…".into());
        std::thread::spawn(move || {
            let result = match omp::executable() {
                Ok(exe) => Ok(exe),
                Err(message) if env::var_os("OMP_BIN").is_some() => Err(message),
                Err(_) if !cfg!(target_arch = "x86_64") => {
                    Err("Автозагрузка доступна только для Windows x64. Укажи OMP_BIN.".into())
                }
                Err(_) => local_data().and_then(|base| {
                    download::ensure(&base, |status| {
                        let _ = tx.send(Notice::Progress(status));
                    })
                }),
            };
            let _ = tx.send(Notice::Finish(result));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::Runtime;
    #[test]
    fn demo_mode_never_launches_an_installer() {
        let rt = Runtime::for_launch(true);
        assert!(rt.exe.is_none() && rt.status.is_none() && rt.rx.is_none());
    }
}

impl Lattice {
    pub(super) fn prepare_omp(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.runtime.start();
        cx.notify();
    }
    pub(super) fn poll_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(rx) = self.runtime.rx.as_ref() {
            let result = match rx.try_recv() {
                Ok(Notice::Progress(status)) => {
                    self.runtime.status = Some(status);
                    cx.notify();
                    continue;
                }
                Ok(Notice::Finish(r)) => r,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Загрузка прервалась. Повтори попытку.".into())
                }
            };
            self.runtime.rx = None;
            self.runtime.status = None;
            match result {
                Ok(path) => {
                    self.runtime.exe = Some(path);
                    if !self.demo && self.has_project() {
                        self.connect(window, cx);
                    }
                }
                Err(message) if !self.demo => self.fail(message, cx),
                Err(_) => {}
            }
            cx.notify();
            break;
        }
    }

    pub(super) fn login_omp(&mut self, cx: &mut Context<Self>) {
        use std::{os::windows::process::CommandExt, process::Command};
        if !self.idle() || self.demo {
            return;
        }
        let Some(exe) = self.runtime.exe.as_deref() else {
            return;
        };
        let open = || -> Result<(), String> {
            // OMP owns its /login flow; Lattice never handles the provider's secrets.
            let folder = local_data()?.join("Lattice").join("setup");
            std::fs::create_dir_all(&folder)
                .map_err(|_| "Не удалось создать каталог настройки OMP.")?;
            Command::new(exe)
                .current_dir(folder)
                .args(["--approval-mode", "always-ask"])
                .creation_flags(0x10) // CREATE_NEW_CONSOLE only on deliberate setup button click.
                .spawn()
                .map_err(|e| format!("Не удалось открыть Oh My Pi: {e}"))?;
            Ok(())
        };
        match open() {
            Ok(()) => self.flash("В окне Oh My Pi выполни /login, затем выбери /model.", cx),
            Err(error) => self.fail(error, cx),
        }
    }
}
