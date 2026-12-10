use crate::i18n;
use crate::models::DumpStatusDto;
use chrono::{DateTime, Local};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct RunnerInner {
    child: Option<Child>,
    is_running: bool,
    mode: String,
    exit_code: i32,
    last_run_time: String,
    logs: Vec<String>,
    exe_path: String,
    output_dir: String,
    reload_pending: bool,
}

#[derive(Clone)]
pub struct UmadumpRunner {
    inner: Arc<Mutex<RunnerInner>>,
}

impl UmadumpRunner {
    pub fn new(exe_path: String, output_dir: String) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RunnerInner {
                child: None,
                is_running: false,
                mode: "idle".to_string(),
                exit_code: 0,
                last_run_time: String::new(),
                logs: Vec::new(),
                exe_path,
                output_dir,
                reload_pending: false,
            })),
        }
    }

    pub fn find_umadump_exe(configured: &str, app_dir: &Path) -> String {
        let cands = [
            configured.to_string(),
            app_dir.join("umadump").join("umadump.exe").to_string_lossy().into_owned(),
            app_dir.join("umadump.exe").to_string_lossy().into_owned(),
        ];
        for c in cands {
            if !c.is_empty() && Path::new(&c).is_file() {
                return c;
            }
        }
        String::new()
    }

    pub fn update_paths(&self, exe_path: String, output_dir: String) {
        let mut g = self.inner.lock().unwrap();
        g.exe_path = exe_path;
        g.output_dir = output_dir;
    }

    pub fn take_reload_pending(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        let p = g.reload_pending;
        g.reload_pending = false;
        p
    }

    pub fn is_running(&self) -> bool {
        let mut g = self.inner.lock().unwrap();
        poll_child_locked(&mut g);
        g.is_running
    }

    pub fn get_status(&self) -> DumpStatusDto {
        let (exe_path, output_dir, is_running, mode, exit_code, last_run_time, logs) = {
            let mut g = self.inner.lock().unwrap();
            poll_child_locked(&mut g);
            (
                g.exe_path.clone(),
                g.output_dir.clone(),
                g.is_running,
                g.mode.clone(),
                g.exit_code,
                g.last_run_time.clone(),
                g.logs.clone(),
            )
        };

        let mut file_timestamps = Vec::new();
        let out_p = Path::new(&output_dir);
        for fname in ["card_data.json", "support_card_data.json", "trained_chara_data.json", "friend_data.json"] {
            let fp = out_p.join(fname);
            let desc = if let Ok(meta) = fs::metadata(&fp) {
                let dt_str = meta
                    .modified()
                    .ok()
                    .map(|t| {
                        let dt: DateTime<Local> = t.into();
                        dt.format("%Y-%m-%d %H:%M:%S").to_string()
                    })
                    .unwrap_or_default();
                format!("{} ({} KB)", dt_str, meta.len() / 1024)
            } else {
                i18n::t("dumper.missing")
            };
            file_timestamps.push((fname.to_string(), desc));
        }

        DumpStatusDto {
            exe_found: !exe_path.is_empty() && Path::new(&exe_path).is_file(),
            exe_path,
            output_dir,
            is_running,
            mode,
            exit_code,
            last_run_time,
            logs,
            file_timestamps,
        }
    }

    pub fn start(&self, mode: &str, verbose: bool, metadata_path: &str) -> Result<String, String> {
        let mut g = self.inner.lock().unwrap();
        if g.is_running {
            return Err(i18n::t("dumper.err_running"));
        }
        if g.exe_path.is_empty() || !Path::new(&g.exe_path).is_file() {
            return Err(i18n::tf("dumper.err_no_exe", &[&g.exe_path]));
        }
        if g.output_dir.is_empty() {
            return Err(i18n::t("dumper.err_no_dir"));
        }
        let _ = fs::create_dir_all(&g.output_dir);

        g.logs.clear();
        let run_mode = if mode == "daemon" { "daemon" } else { "once" };
        g.mode = run_mode.to_string();
        g.exit_code = 0;

        let mut cmd = Command::new(&g.exe_path);
        if let Some(parent) = PathBuf::from(&g.exe_path).parent() {
            cmd.current_dir(parent);
        }
        cmd.arg("--rerun-mode").arg(run_mode);
        if run_mode == "daemon" {
            cmd.arg("--poll-interval").arg("3");
        }
        cmd.arg("--no-update-check");
        cmd.arg("--output-dir").arg(g.output_dir.trim_end_matches('\\'));
        if !metadata_path.trim().is_empty() {
            cmd.arg("--metadata-path").arg(metadata_path.trim());
        }
        if verbose {
            cmd.arg("--verbose");
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);

        let start_msg = i18n::tf("dumper.log_start", &[&g.exe_path, run_mode]);
        append_log_locked(&mut g.logs, &start_msg);
        append_log_locked(&mut g.logs, &i18n::t("dumper.log_waiting"));

        let mut child = cmd.spawn().map_err(|e| i18n::tf("dumper.err_spawn", &[&e.to_string()]))?;

        if let Some(stdout) = child.stdout.take() {
            let arc = Arc::clone(&self.inner);
            thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let lower = line.to_lowercase();
                    let trigger = lower.contains("wrote json")
                        || lower.contains("exported")
                        || lower.contains("saved")
                        || lower.contains("friend_data")
                        || lower.contains("trained_chara_data")
                        || lower.contains("support_card_data")
                        || lower.contains("card_data");
                    let mut guard = arc.lock().unwrap();
                    append_log_locked(&mut guard.logs, &line);
                    if trigger {
                        guard.reload_pending = true;
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let arc = Arc::clone(&self.inner);
            thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    let mut guard = arc.lock().unwrap();
                    append_log_locked(&mut guard.logs, &format!("[STDERR] {}", line));
                }
            });
        }

        g.child = Some(child);
        g.is_running = true;
        Ok(i18n::tf("dumper.started", &[run_mode]))
    }

    pub fn stop(&self) -> Result<String, String> {
        let mut g = self.inner.lock().unwrap();
        if !g.is_running {
            return Err(i18n::t("dumper.err_not_running"));
        }
        if let Some(mut child) = g.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        g.is_running = false;
        append_log_locked(&mut g.logs, &i18n::t("dumper.log_stopped"));
        Ok(i18n::t("dumper.stopped"))
    }
}

fn poll_child_locked(g: &mut RunnerInner) {
    if let Some(child) = g.child.as_mut() {
        if let Ok(Some(status)) = child.try_wait() {
            let code = status.code().unwrap_or(0);
            g.is_running = false;
            g.exit_code = code;
            g.last_run_time = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let tm = Local::now().format("%H:%M:%S").to_string();
            let cd = code.to_string();
            g.logs.push(i18n::tf("dumper.log_exited", &[&tm, &cd]));
            g.child = None;
            if code == 0 {
                g.reload_pending = true;
            }
        }
    }
}

fn append_log_locked(logs: &mut Vec<String>, line: &str) {
    if logs.len() > 500 {
        logs.remove(0);
    }
    logs.push(format!("{} {}", Local::now().format("%H:%M:%S"), line));
}
