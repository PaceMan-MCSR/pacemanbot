use std::{
    io::{BufRead, BufReader, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use super::{MockDiscord, MockPaceman};

/// The real bot binary, configured to reach only the mocks.
pub struct Bot {
    child: Child,
    log: Arc<Mutex<String>>,
    dir: PathBuf,
}

impl Bot {
    pub fn spawn(discord: &MockDiscord, paceman: &MockPaceman) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pacemanbot-e2e-{}-{}",
            std::process::id(),
            discord.port()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // A clean environment and working directory keep a developer's .env out.
        let mut child = Command::new(env!("CARGO_BIN_EXE_pacemanbot"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("BOT_TOKEN", super::discord::BOT_TOKEN)
            .env("DISCORD_API_URL", discord.url())
            .env("API_AUTH_KEY", super::paceman::WS_KEY)
            .env("WS_URL", paceman.ws_url())
            .env("WS_HOST", paceman.host())
            .env(
                "USER_SERVICE_PROFILE_API",
                format!("{}/api/us", paceman.url()),
            )
            .env(
                "BOT_ACTIVE_RUNS_URL",
                format!(
                    "{}/api/ars/liveruns?gameVersion=1.15.2&liveOnly=false",
                    paceman.url()
                ),
            )
            .env("BOT_HEAD_CACHE_DIR", dir.join("heads"))
            // Any HTTP request that is not for a mock fails instead of
            // reaching the internet.
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .env("NO_PROXY", "127.0.0.1,localhost")
            .current_dir(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start pacemanbot");
        let log = Arc::new(Mutex::new(String::new()));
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
        Self { child, log, dir }
    }

    /// Everything the bot printed so far.
    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
