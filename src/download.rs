//! Windows runtime bootstrap. One pinned official release, never shell scripts,
//! PATH changes or elevation. The same byte-verification path is used by tests.
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const URL: &str =
    "https://github.com/can1357/oh-my-pi/releases/download/v19.7.0/omp-windows-x64.exe";
const SIZE: u64 = 333_872_896;
const SHA256: &str = "43ab1df0c9280f422036f88ac43d76f5c7e6117727ecc543a2d26c5496907e61";

fn checked_copy(
    mut input: impl Read,
    mut output: impl Write,
    size: u64,
    hash: &str,
    mut progress: impl FnMut(u8),
) -> Result<(), String> {
    let mut sha = Sha256::new();
    let mut bytes = 0u64;
    let mut buf = vec![0u8; 128 * 1024];
    let mut previous = 0u8;
    loop {
        let n = input
            .read(&mut buf)
            .map_err(|_| "Чтение OMP прервано. Проверь сеть и повтори.".to_string())?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > size {
            return Err("Размер файла не совпадает. Запуск отменён.".into());
        }
        sha.update(&buf[..n]);
        output.write_all(&buf[..n]).map_err(|_| {
            "Не удалось сохранить OMP. Проверь свободное место и права на папку.".to_string()
        })?;
        let percent = (bytes * 100 / size) as u8;
        if percent != previous {
            progress(percent);
            previous = percent;
        }
    }
    if bytes != size {
        return Err("Получен неполный файл OMP. Повтори загрузку.".into());
    }
    if format!("{:x}", sha.finalize()) != hash {
        return Err("SHA-256 не совпадает с релизом OMP. Файл отклонён.".into());
    }
    Ok(())
}

fn install(
    input: impl Read,
    dest: &Path,
    size: u64,
    hash: &str,
    progress: impl FnMut(u8),
) -> Result<(), String> {
    let parent = dest.parent().ok_or("Недоступен каталог OMP.")?;
    let mut temp = tempfile::Builder::new()
        .prefix("omp-")
        .suffix(".part")
        .tempfile_in(parent)
        .map_err(|_| "Не удаётся создать временный файл для OMP.")?;
    checked_copy(input, &mut temp, size, hash, progress)?;
    temp.as_file_mut()
        .sync_all()
        .map_err(|_| "Не удалось записать OMP на диск.")?;
    // Same directory => rename on the same volume. No partially written executable.
    temp.persist(dest)
        .map_err(|_| "Не удалось заменить OMP. Закрой другие экземпляры и повтори.".to_string())?;
    Ok(())
}

pub fn ensure(base: &Path, mut notify: impl FnMut(String)) -> Result<PathBuf, String> {
    if !base.is_absolute() {
        return Err("Для загрузки OMP нужен полный путь к LocalAppData.".into());
    }
    let dir = base.join("Lattice").join("runtime").join("19.7.0");
    fs::create_dir_all(&dir).map_err(|_| "Недоступна папка Lattice в LocalAppData.")?;
    let exe = dir.join("omp.exe");
    if let Ok(existing) = File::open(&exe) {
        notify("Проверяю Oh My Pi…".into());
        if existing
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == SIZE)
            && checked_copy(existing, std::io::sink(), SIZE, SHA256, |_| {}).is_ok()
        {
            return Ok(exe);
        }
    }
    notify("Скачиваю Oh My Pi 19.7.0 с GitHub · 334 МБ".into());
    let agent = ureq::config::Config::builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .proxy(
            std::env::var("HTTPS_PROXY")
                .or_else(|_| std::env::var("https_proxy"))
                .ok()
                .and_then(|s| ureq::Proxy::new(&s).ok())
                .or_else(ureq::Proxy::try_from_env),
        )
        .https_only(true)
        .max_redirects(6)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(90)))
        .timeout_global(Some(Duration::from_secs(2400)))
        .build()
        .new_agent();
    let mut response = agent
        .get(URL)
        .header("User-Agent", "Lattice/0.2.0")
        .call()
        .map_err(|err| match err {
            ureq::Error::StatusCode(code) => {
                format!("Сервер загрузки OMP ответил HTTP {code}. Повтори позже.")
            }
            _ => "Не удалось скачать OMP. Проверь интернет, доступ к GitHub и повтори.".to_string(),
        })?;
    if response.status() != 200 || response.body().content_length().is_some_and(|s| s != SIZE) {
        return Err("Неверный размер ответа GitHub. Загрузка отменена.".into());
    }
    install(
        response.body_mut().as_reader(),
        &exe,
        SIZE,
        SHA256,
        |percent| {
            notify(format!("Скачиваю Oh My Pi · {percent}% из 334 МБ"));
        },
    )?;
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    #[test]
    fn exact_data_only() {
        let mut values = vec![];
        let mut dst = vec![];
        checked_copy(&b"abc"[..], &mut dst, 3, ABC, |p| values.push(p)).unwrap();
        assert_eq!(dst, b"abc");
        assert_eq!(values, vec![100]);
    }
    #[test]
    fn wrong_hash_truncated_or_oversize_never_publish() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("omp.exe");
        for bytes in [&b"ab"[..], &b"abd"[..], &b"abcd"[..]] {
            assert!(install(bytes, &exe, 3, ABC, |_| {}).is_err());
            assert!(!exe.exists());
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }
    #[test]
    fn failed_replacement_preserves_old_copy() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("omp.exe");
        fs::write(&exe, b"old").unwrap();
        assert!(install(&b"bad"[..], &exe, 3, ABC, |_| {}).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        install(&b"abc"[..], &exe, 3, ABC, |_| {}).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"abc");
    }
}
