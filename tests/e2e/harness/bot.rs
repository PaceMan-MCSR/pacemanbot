use std::{
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use super::{MockDiscord, MockPaceman};

/// The real bot binary, configured to reach only the mocks.
pub struct Bot {
    child: Child,
    log: Arc<Mutex<String>>,
    dir: PathBuf,
    env: Vec<(String, String)>,
}

impl Bot {
    /// Starts the bot. `overrides` set (`Some`) or remove (`None`) variables
    /// of the environment the mocks need.
    pub fn spawn(
        discord: &MockDiscord,
        paceman: &MockPaceman,
        overrides: &[(String, Option<String>)],
    ) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pacemanbot-e2e-{}-{}",
            std::process::id(),
            discord.port()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut env: Vec<(String, String)> = [
            ("PATH", std::env::var("PATH").unwrap_or_default()),
            ("BOT_TOKEN", super::discord::BOT_TOKEN.into()),
            ("DISCORD_API_URL", discord.url()),
            ("API_AUTH_KEY", super::paceman::WS_KEY.into()),
            ("WS_URL", paceman.ws_url()),
            ("WS_HOST", paceman.host()),
            (
                "USER_SERVICE_PROFILE_API",
                format!("{}/api/us", paceman.url()),
            ),
            (
                "BOT_ACTIVE_RUNS_URL",
                format!(
                    "{}/api/ars/liveruns?gameVersion=1.7.10&liveOnly=false",
                    paceman.url()
                ),
            ),
            (
                "BOT_HEAD_CACHE_DIR",
                dir.join("heads").to_string_lossy().into(),
            ),
            // Any HTTP request that is not for a mock fails instead of
            // reaching the internet.
            ("HTTPS_PROXY", "http://127.0.0.1:9".into()),
            ("HTTP_PROXY", "http://127.0.0.1:9".into()),
            ("NO_PROXY", "127.0.0.1,localhost".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        for (key, value) in overrides {
            env.retain(|(k, _)| k != key);
            if let Some(value) = value {
                env.push((key.clone(), value.clone()));
            }
        }
        let log = Arc::new(Mutex::new(String::new()));
        let child = launch(&env, &dir, &log);
        Self {
            child,
            log,
            dir,
            env,
        }
    }

    /// Everything the bot printed so far, across restarts.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }

    /// The version-specific directory under `BOT_HEAD_CACHE_DIR` (unless
    /// overridden); it survives [`Bot::relaunch`].
    pub fn head_cache_dir(&self) -> PathBuf {
        self.dir.join("heads").join("1.7.10")
    }

    /// The SQLite file the bot uses unless `BOT_DB_PATH` is overridden: the
    /// working directory is per bot, so the file survives [`Bot::relaunch`].
    pub fn db_path(&self) -> PathBuf {
        self.dir.join("pacemanbot-1.7.db")
    }

    /// Sends a signal by name (`"TERM"`, `"INT"`, `"HUP"`), as `kill -<name>` does.
    #[cfg(unix)]
    pub fn signal(&self, name: &str) {
        let status = Command::new("/bin/kill")
            .arg(format!("-{name}"))
            .arg(self.child.id().to_string())
            .status()
            .expect("run /bin/kill");
        assert!(status.success(), "kill -{name} failed");
    }

    /// Kills the process, as a crash or `systemctl kill` would.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Starts the process again with the same environment and directories.
    pub fn relaunch(&mut self) {
        self.kill();
        self.log
            .lock()
            .unwrap()
            .push_str("=== e2e: bot restarted ===\n");
        self.child = launch(&self.env, &self.dir, &self.log);
    }

    /// Waits for the process to exit on its own and returns its status.
    pub async fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the bot did not exit within {timeout:?}\n\nbot log:\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

fn launch(env: &[(String, String)], dir: &PathBuf, log: &Arc<Mutex<String>>) -> Child {
    // A clean environment and working directory keep a developer's .env out.
    let mut child = Command::new(env!("CARGO_BIN_EXE_pacemanbot"))
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start pacemanbot");
    let pipes: [Box<dyn Read + Send>; 2] = [
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    for pipe in pipes {
        let log = log.clone();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                let mut log = log.lock().unwrap();
                log.push_str(&line);
                log.push('\n');
            }
        });
    }
    child
}

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
