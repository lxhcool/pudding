use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        LazyLock,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::{Com::CoCreateGuid, Threading::CREATE_NO_WINDOW};

const SITE: &str = "https://pudding.lxhcoool.cn/downloads";
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(15 * 60);
pub const NOTIFIED_FILE: &str = "last-update-notification.json";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub static HISTORY: LazyLock<Vec<Log>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../releases.json")).expect("bundled release notes")
});

#[derive(Clone, Deserialize)]
pub struct Log {
    pub version: String,
    pub date: String,
    pub notes: Vec<String>,
}

#[derive(Clone, Deserialize)]
pub struct Release {
    #[serde(flatten)]
    pub log: Log,
    sha256: String,
    size_bytes: Option<u64>,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(flatten)]
    release: Release,
    #[serde(default)]
    history: Vec<Log>,
}

#[derive(Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading {
        received: u64,
        total: Option<u64>,
    },
    Installing,
    Failed(String),
}

enum Report {
    Checked { status: Status, logs: Vec<Log> },
    Install(Status),
}

pub struct Updater {
    pub status: Status,
    history: BTreeMap<[u32; 3], Log>,
    job: Option<Receiver<Report>>,
    background: bool,
    next_check: Instant,
    last_notified: Option<String>,
    next_notice: Instant,
}

impl Updater {
    pub fn new(last_notified: Option<String>, now: Instant) -> Self {
        Self {
            status: Status::Idle,
            history: HISTORY
                .iter()
                .filter_map(|log| Some((version(&log.version)?, log.clone())))
                .collect(),
            job: None,
            background: false,
            next_check: now + Duration::from_secs(10),
            last_notified,
            next_notice: now,
        }
    }

    pub fn history(&self) -> impl Iterator<Item = &Log> {
        self.history.values().rev()
    }

    pub fn check_if_due(&mut self, now: Instant) {
        if now >= self.next_check && self.job.is_none() {
            self.start_check(true);
        }
    }

    pub fn check_now(&mut self) {
        if self.job.is_some() {
            if self.background {
                self.background = false;
                self.status = Status::Checking;
            }
            return;
        }
        self.start_check(false);
    }

    fn start_check(&mut self, background: bool) {
        self.background = background;
        if !background {
            self.status = Status::Checking;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(check());
        });
    }

    pub fn install_available(&mut self) {
        let Status::Available(release) = &self.status else {
            return;
        };
        let release = release.clone();
        self.background = false;
        self.status = Status::Downloading {
            received: 0,
            total: release.size_bytes,
        };
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        thread::spawn(move || {
            let result = install(&release, &tx).map(|_| Status::Current);
            let _ = tx.send(Report::Install(result.unwrap_or_else(Status::Failed)));
        });
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let Some(rx) = &self.job else { return false };
        let mut changed = false;
        loop {
            let status = match rx.try_recv() {
                Ok(Report::Checked { status, logs }) => {
                    for log in logs {
                        if let Some(number) = version(&log.version) {
                            self.history.insert(number, log);
                        }
                    }
                    status
                }
                Ok(Report::Install(status)) => status,
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => Status::Failed("更新任务中断，请重试。".into()),
            };
            if !matches!(status, Status::Downloading { .. } | Status::Installing) {
                self.job = None;
                let failed = matches!(status, Status::Failed(_));
                self.next_check = now
                    + if failed {
                        RETRY_INTERVAL
                    } else {
                        CHECK_INTERVAL
                    };
                let background = std::mem::take(&mut self.background);
                if background && failed {
                    return false;
                }
                self.status = status;
                return true;
            }
            self.status = status;
            changed = true;
        }
    }

    pub fn notify_if_available(
        &mut self,
        now: Instant,
        show: impl FnOnce(&str) -> bool,
    ) -> Option<&str> {
        let Status::Available(release) = &self.status else {
            return None;
        };
        let version = release.log.version.as_str();
        if self.last_notified.as_deref() == Some(version) || now < self.next_notice {
            return None;
        }
        if !show(version) {
            self.next_notice = now + Duration::from_secs(60);
            return None;
        }
        self.last_notified = Some(version.to_owned());
        Some(version)
    }
}

fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut result = [0; 3];
    for value in &mut result {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn valid_notes(log: &Log) -> bool {
    log.date.chars().count() <= 32
        && log.notes.len() <= 64
        && log.notes.iter().all(|s| s.chars().count() <= 300)
}

fn parse_manifest(bytes: &[u8], current: &str) -> Result<(Status, Vec<Log>), String> {
    let invalid = || "官网更新清单格式有误，请稍后重试。".to_string();
    let Manifest {
        release,
        mut history,
    } = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let remote = version(&release.log.version).ok_or_else(invalid)?;
    if release.sha256.len() != 64
        || !release.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        || release
            .size_bytes
            .is_some_and(|size| !(1..=MAX_ARCHIVE_BYTES).contains(&size))
        || !valid_notes(&release.log)
    {
        return Err(invalid());
    }
    history.retain(|log| valid_notes(log) && version(&log.version).is_some_and(|v| v < remote));
    history.push(release.log.clone());
    let status = if remote > version(current).ok_or_else(invalid)? {
        Status::Available(release)
    } else {
        Status::Current
    };
    Ok((status, history))
}

fn system_tool(name: &str) -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut cmd = Command::new(PathBuf::from(root).join("System32").join(name));
    cmd.creation_flags(CREATE_NO_WINDOW.0);
    cmd
}

fn download() -> Command {
    let mut cmd = system_tool("curl.exe");
    cmd.args([
        "--disable",
        "--fail",
        "--silent",
        "--show-error",
        "--proto",
        "=https",
        "--connect-timeout",
        "8",
    ]);
    cmd
}

fn fetch_manifest() -> Result<(Status, Vec<Log>), String> {
    let result = download()
        .args([
            "--max-time",
            "15",
            "--max-filesize",
            "65536",
            "--header",
            "Cache-Control: no-cache",
        ])
        .arg(format!("{SITE}/latest.json"))
        .output()
        .map_err(|_| "无法启动 Windows 下载工具。".to_string())?;
    if !result.status.success() {
        return Err("暂时无法读取官网更新清单，请检查网络后重试。".into());
    }
    parse_manifest(&result.stdout, VERSION)
}

fn check() -> Report {
    let (status, logs) = fetch_manifest().unwrap_or_else(|reason| (Status::Failed(reason), vec![]));
    Report::Checked { status, logs }
}

fn install(release: &Release, tx: &Sender<Report>) -> Result<(), String> {
    let id = unsafe { CoCreateGuid() }.map_err(|_| "无法创建更新目录。".to_owned())?;
    let stage = std::env::temp_dir().join(format!("Pudding-update-{:x}", id.to_u128()));
    fs::create_dir(&stage).map_err(|_| "无法创建更新目录。".to_owned())?;
    let result = download_and_install(&stage, release, tx);
    // After a successful handoff the independent installer owns this directory.
    if result.is_err() {
        for file in ["package.zip", "Apply-Update.ps1"] {
            let _ = fs::remove_file(stage.join(file));
        }
        let _ = fs::remove_dir(stage);
    }
    result
}

fn download_archive(
    command: &mut Command,
    path: &Path,
    total: Option<u64>,
    tx: &Sender<Report>,
) -> Result<(), String> {
    let mut file = fs::File::create(path).map_err(|_| "无法创建更新包文件。")?;
    let mut child = command
        .args([
            "--max-time",
            "150",
            "--max-filesize",
            &MAX_ARCHIVE_BYTES.to_string(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 Windows 下载工具。".to_owned())?;
    let mut stream = child.stdout.take().expect("piped curl output");
    let mut buffer = [0; 32 * 1024];
    let mut received = 0;
    let mut last_report = None;
    let transfer = (|| -> Result<(), &str> {
        loop {
            let count = stream
                .read(&mut buffer)
                .map_err(|_| "更新包下载中断，请重试。")?;
            if count == 0 {
                break;
            }
            received += count as u64;
            if received > total.unwrap_or(MAX_ARCHIVE_BYTES) {
                return Err("更新包大小异常，请重新检查更新。");
            }
            file.write_all(&buffer[..count])
                .map_err(|_| "无法写入更新包，请检查可用磁盘空间。")?;
            let now = Instant::now();
            if last_report.is_none_or(|last| now.duration_since(last) >= Duration::from_millis(100))
            {
                let _ = tx.send(Report::Install(Status::Downloading { received, total }));
                last_report = Some(now);
            }
        }
        Ok(())
    })();
    drop(stream);
    if transfer.is_err() {
        let _ = child.kill();
    }
    let exit = child.wait();
    transfer?;
    if !exit.is_ok_and(|status| status.success()) || received == 0 {
        return Err("更新包下载失败，请重试。".into());
    }
    if total.is_some_and(|size| size != received) {
        return Err("更新包大小与清单不符，请重新检查更新。".into());
    }
    Ok(())
}

fn download_and_install(
    stage: &Path,
    release: &Release,
    tx: &Sender<Report>,
) -> Result<(), String> {
    let next = &release.log.version;
    download_archive(
        download().arg(format!("{SITE}/Pudding-Rust-{next}-win-x64.zip")),
        &stage.join("package.zip"),
        release.size_bytes,
        tx,
    )?;
    let _ = tx.send(Report::Install(Status::Installing));
    let script = stage.join("Apply-Update.ps1");
    fs::write(&script, include_bytes!("../Apply-Update.ps1"))
        .map_err(|_| "无法准备安装程序。".to_owned())?;
    let output = system_tool(r"WindowsPowerShell\v1.0\powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script)
        .arg("-Target")
        .arg(std::env::current_exe().map_err(|_| "无法定位当前程序。".to_owned())?)
        .arg("-RunningPid")
        .arg(std::process::id().to_string())
        .args(["-Version", next, "-ExpectedHash", &release.sha256])
        .output()
        .map_err(|_| "无法启动安装程序。".to_owned())?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stdout);
        return Err(match detail.trim() {
            "hash" => "更新包校验失败，请重新检查更新。",
            "writable" => "安装目录不可写，请将 Pudding 移到可写目录后重试。",
            _ => "更新安装失败，请重新检查更新。",
        }
        .to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    #[test]
    fn download_reports_written_bytes_before_the_response_finishes() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/archive.zip", server.local_addr().unwrap());
        let (resume, paused) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let path = std::env::temp_dir().join(format!(
            "pudding-progress-{:x}.zip",
            unsafe { CoCreateGuid() }.unwrap().to_u128()
        ));
        let fetch = |total| {
            let mut cmd = system_tool("curl.exe");
            cmd.args(["--disable", "--silent", "--noproxy", "*", &url]);
            download_archive(&mut cmd, &path, total, &tx)
        };
        let server_thread = thread::spawn(move || {
            for index in 0..4 {
                let (mut socket, _) = server.accept().unwrap();
                let mut request = BufReader::new(&socket);
                let mut line = String::new();
                while request.read_line(&mut line).unwrap() != 0 && line != "\r\n" {
                    line.clear();
                }
                socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 32768\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                socket.write_all(&[1; 16384]).unwrap();
                if index == 0 {
                    paused.recv_timeout(Duration::from_secs(8)).unwrap();
                }
                socket.write_all(&[2; 16384]).unwrap();
            }
        });
        thread::scope(|threads| {
            let first = threads.spawn(|| fetch(Some(32768)));
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(8)),
                Ok(Report::Install(Status::Downloading {
                    received: 1..=16384,
                    total: Some(32768)
                }))
            ));
            resume.send(()).unwrap();
            first.join().unwrap().unwrap();
        });
        assert_eq!(fs::read(&path).unwrap(), [[1; 16384], [2; 16384]].concat());
        assert!(fetch(None).is_ok());
        assert!(fetch(Some(65536)).is_err());
        assert!(fetch(Some(8192)).is_err());
        server_thread.join().unwrap();
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn progress_keeps_the_job_active_until_a_terminal_result() {
        let (tx, rx) = mpsc::channel();
        let now = Instant::now();
        let mut updater = Updater {
            job: Some(rx),
            ..Updater::new(None, now)
        };
        for received in [4, 8] {
            tx.send(Report::Install(Status::Downloading {
                received,
                total: Some(16),
            }))
            .unwrap();
        }
        assert!(updater.poll(now));
        updater.check_now();
        updater.install_available();
        assert!(matches!(
            updater.status,
            Status::Downloading { received: 8, .. }
        ));
        assert!(!updater.poll(now));
        tx.send(Report::Install(Status::Installing)).unwrap();
        assert!(updater.poll(now) && updater.job.is_some());
        tx.send(Report::Install(Status::Current)).unwrap();
        drop(tx);
        assert!(updater.poll(now) && updater.job.is_none());
        assert!(matches!(updater.status, Status::Current));
    }

    #[test]
    fn background_checks_notify_once_and_never_start_downloads() {
        let now = Instant::now();
        let mut updater = Updater::new(None, now);
        updater.check_if_due(now);
        assert!(updater.job.is_none());
        let available = |v: &str| {
            Status::Available(Release {
                log: Log {
                    version: v.to_string(),
                    date: String::new(),
                    notes: Vec::new(),
                },
                sha256: "a".repeat(64),
                size_bytes: None,
            })
        };
        let (tx, rx) = mpsc::channel();
        updater.background = true;
        updater.job = Some(rx);
        tx.send(Report::Checked {
            status: available("1.2.3"),
            logs: vec![],
        })
        .unwrap();
        assert!(updater.poll(now) && updater.job.is_none());
        assert!(matches!(updater.status, Status::Available(_)));
        assert!(updater.notify_if_available(now, |_| false).is_none());
        assert!(
            updater
                .notify_if_available(now, |_| panic!("retry too soon"))
                .is_none()
        );
        let later = now + Duration::from_secs(61);
        assert_eq!(updater.notify_if_available(later, |_| true), Some("1.2.3"));
        let mut restarted = Updater::new(updater.last_notified.clone(), later);
        restarted.status = available("1.2.3");
        assert!(
            restarted
                .notify_if_available(later, |_| panic!("duplicate notice"))
                .is_none()
        );
        restarted.status = available("1.2.4");
        assert_eq!(
            restarted.notify_if_available(later, |_| true),
            Some("1.2.4")
        );
        assert_eq!(updater.next_check, now + CHECK_INTERVAL);

        let (tx, rx) = mpsc::channel();
        updater.background = true;
        updater.job = Some(rx);
        tx.send(Report::Checked {
            status: Status::Failed("offline".into()),
            logs: vec![],
        })
        .unwrap();
        assert!(!updater.poll(later));
        assert!(matches!(updater.status, Status::Available(_)));
        assert_eq!(updater.next_check, later + RETRY_INTERVAL);
    }

    #[test]
    fn manual_check_joins_an_in_flight_background_check() {
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        let mut updater = Updater {
            job: Some(rx),
            background: true,
            ..Updater::new(None, now)
        };
        updater.check_now();
        assert!(!updater.background && matches!(updater.status, Status::Checking));
        tx.send(Report::Checked {
            status: Status::Failed("offline".into()),
            logs: vec![],
        })
        .unwrap();
        assert!(updater.poll(now));
        assert!(matches!(updater.status, Status::Failed(_)));
    }

    #[test]
    fn manifest_compares_numeric_versions_and_requires_an_archive_digest() {
        let mut manifest = serde_json::json!({"version":"1.10.0","date":"2026-12-06","notes":["更新"],"sha256":"a".repeat(64)});
        let parse = |m: &serde_json::Value, current| {
            parse_manifest(&serde_json::to_vec(m).unwrap(), current).map(|(status, _)| status)
        };
        assert!(matches!(
            parse(&manifest, "1.9.99"),
            Ok(Status::Available(_))
        ));
        assert!(matches!(parse(&manifest, "1.10.0"), Ok(Status::Current)));
        assert!(matches!(parse(&manifest, "2.0.0"), Ok(Status::Current)));
        manifest["size_bytes"] = 12345.into();
        assert!(matches!(
            parse(&manifest, "1.9.99"),
            Ok(Status::Available(Release {
                size_bytes: Some(12345),
                ..
            }))
        ));
        for size in [0, MAX_ARCHIVE_BYTES + 1] {
            manifest["size_bytes"] = size.into();
            assert!(parse(&manifest, "1.9.99").is_err());
        }
        manifest["size_bytes"] = 12345.into();
        manifest["version"] = "../2.0.0".into();
        assert!(parse(&manifest, "1.0.0").is_err());
        manifest["version"] = "2.0.0".into();
        manifest["sha256"] = "broken".into();
        assert!(parse(&manifest, "1.0.0").is_err());
        assert!(
            HISTORY
                .iter()
                .all(|r| version(&r.version).is_some() && !r.notes.is_empty())
        );
    }

    #[test]
    fn current_clients_refresh_notes_and_keep_them_if_the_next_check_fails() {
        let now = Instant::now();
        let mut updater = Updater::new(None, now);
        let installed = HISTORY.first().unwrap();
        let manifest = serde_json::json!({
            "version": installed.version,
            "date": installed.date,
            "notes": ["官网日志"],
            "sha256": "a".repeat(64),
            "history": [
                {"version": "0.1.300", "date": "2026-12-09", "notes": ["补发日志"]},
                {"version": installed.version, "date": installed.date, "notes": ["重复日志"]},
                {"version": "1.2.0", "date": installed.date, "notes": ["无效的未来版本"]}
            ]
        });
        let (status, logs) =
            parse_manifest(&serde_json::to_vec(&manifest).unwrap(), &installed.version).unwrap();
        let (tx, rx) = mpsc::channel();
        updater.job = Some(rx);
        tx.send(Report::Checked { status, logs }).unwrap();
        assert!(updater.poll(now));
        assert!(matches!(updater.status, Status::Current));
        let mut notes = updater.history();
        assert_eq!(notes.next().unwrap().notes, ["官网日志"]);
        assert_eq!(notes.filter(|log| log.version == "0.1.300").count(), 1);
        assert_eq!(updater.history().count(), HISTORY.len() + 1);

        let (tx, rx) = mpsc::channel();
        updater.job = Some(rx);
        tx.send(Report::Checked {
            status: Status::Failed("offline".into()),
            logs: vec![],
        })
        .unwrap();
        assert!(updater.poll(now));
        assert_eq!(updater.history().next().unwrap().notes, ["官网日志"]);
    }
}
