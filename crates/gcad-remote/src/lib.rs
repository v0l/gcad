use anyhow::{Context, Result, anyhow, bail};
use gcad_brep as model;
use gcad_sim as sim;
use gcad_sims_proto::{self as proto, ApiError, Job, JobState, Submit};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use proto::DEFAULT_SERVER;
const POLL: Duration = Duration::from_secs(2);

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    server: Option<String>,
    token: Option<String>,
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("gcad").join("remote.toml"))
}

fn saved() -> Saved {
    let mut file = read_file_config();
    if let Some(token) = file.token.clone() {
        if store_token(&token).is_ok() {
            let mut cleaned = Saved {
                server: file.server.clone(),
                token: None,
            };
            let _ = write_file_config(&cleaned);
            cleaned.token = Some(token);
            tracing::info!("moved the remote token from remote.toml to the credential store");
            return cleaned;
        }
        return file;
    }
    file.token = load_token();
    file
}

fn read_file_config() -> Saved {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

fn entry() -> Result<std::sync::Arc<keyring::Entry>, keyring::Error> {
    if std::env::var_os("GCAD_NO_KEYRING").is_some() {
        return Err(keyring::Error::NoStorageAccess("GCAD_NO_KEYRING is set".into()));
    }
    static ENTRIES: std::sync::Mutex<Vec<(String, std::sync::Arc<keyring::Entry>)>> =
        std::sync::Mutex::new(Vec::new());
    let user = config_path().map(|p| p.display().to_string()).unwrap_or_default();
    let mut entries = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, found)) = entries.iter().find(|(key, _)| *key == user) {
        return Ok(found.clone());
    }
    let made = std::sync::Arc::new(keyring::Entry::new("gcad-remote", &user)?);
    entries.push((user, made.clone()));
    Ok(made)
}

pub fn use_memory_store() {
    keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
}

fn store_token(token: &str) -> Result<(), keyring::Error> {
    let entry = entry()?;
    entry.set_password(token)?;
    match entry.get_password() {
        Ok(back) if back == token => Ok(()),
        Ok(_) => Err(keyring::Error::NoEntry),
        Err(e) => Err(e),
    }
}

fn load_token() -> Option<String> {
    entry().ok()?.get_password().ok()
}

fn write_file_config(saved: &Saved) -> Result<PathBuf> {
    let path = config_path().ok_or_else(|| anyhow!("there is no HOME to keep the token in"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, toml::to_string(saved)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(path)
}

fn save(server: &str, token: &str) -> Result<String> {
    store_token(token).map_err(|e| {
        anyhow!(
            "the platform credential store is not available ({e}); nothing was saved. \
             Set GCAD_SIMS_TOKEN in the environment instead"
        )
    })?;
    write_file_config(&Saved {
        server: Some(server.to_string()),
        token: None,
    })?;
    Ok("the platform credential store".to_string())
}

fn server_of(given: Option<&str>) -> String {
    given
        .map(str::to_string)
        .or_else(|| std::env::var("GCAD_SIMS_SERVER").ok())
        .or_else(|| saved().server)
        .unwrap_or_else(|| DEFAULT_SERVER.to_string())
        .trim_end_matches('/')
        .to_string()
}

fn explain(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::Status(code, response) => {
            let text = response.into_string().unwrap_or_default();
            let reply: ApiError = serde_json::from_str(&text).unwrap_or(ApiError {
                error: text,
                ..Default::default()
            });
            let mut out = format!("the sims server said: {}", reply.error);
            if code == 402 {
                out.push_str(&format!(
                    "\ntop up at {} with the id from `gcad remote account`",
                    proto::shop_or_default(reply.shop_url.as_deref())
                ));
            }
            anyhow!(out)
        }
        other => anyhow!("cannot reach the sims server: {other}"),
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(300))
        .build()
}

fn read<T: DeserializeOwned>(response: ureq::Response) -> Result<T> {
    response
        .into_json()
        .context("reading the sims server's reply")
}

fn status_at(server: &str) -> Result<proto::Status> {
    read(
        agent()
            .get(&format!("{server}/api/status"))
            .call()
            .map_err(explain)?,
    )
}

pub struct Client {
    agent: ureq::Agent,
    server: String,
    token: String,
}

impl Client {
    pub fn open() -> Result<Client> {
        let token = std::env::var("GCAD_SIMS_TOKEN")
            .ok()
            .or_else(|| saved().token)
            .ok_or_else(|| {
                anyhow!(
                    "no sims account yet; run `gcad remote signup` or `gcad remote login TOKEN`"
                )
            })?;
        Ok(Client {
            agent: agent(),
            server: server_of(None),
            token,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/{path}", self.server)
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        read(
            self.agent
                .get(&self.url(path))
                .set("Authorization", &format!("Bearer {}", self.token))
                .call()
                .map_err(explain)?,
        )
    }

    fn post<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        read(
            self.agent
                .post(&self.url(path))
                .set("Authorization", &format!("Bearer {}", self.token))
                .call()
                .map_err(explain)?,
        )
    }

    fn download(&self, job: &str, name: &str) -> Result<Vec<u8>> {
        let response = self
            .agent
            .get(&self.url(&format!("jobs/{job}/files/{name}")))
            .set("Authorization", &format!("Bearer {}", self.token))
            .call()
            .map_err(explain)?;
        let mut bytes = Vec::new();
        response.into_reader().read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

pub fn euros(cents: i64) -> String {
    format!("€{}.{:02}", cents / 100, cents % 100)
}

pub fn duration(seconds: f64) -> String {
    let s = seconds.round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        _ => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
    }
}

pub fn create_account(server: Option<&str>) -> Result<(proto::NewAccount, String, String)> {
    if saved().token.is_some() && server.is_none() {
        bail!(
            "there is already an account in {}; `gcad remote account` shows it",
            config_path().unwrap_or_default().display()
        );
    }
    let server = server_of(server);
    let made: proto::NewAccount = read(
        agent()
            .post(&format!("{server}/api/accounts"))
            .call()
            .map_err(explain)?,
    )?;
    let path = save(&server, &made.token)?;
    Ok((made, server, path))
}

pub fn signup(server: Option<&str>) -> Result<()> {
    let (made, server, path) = create_account(server)?;
    println!("account {} on {server}", made.id);
    println!("token saved in {path}");
    println!(
        "top it up at {} with that account id, then run `gcad sim FILE --remote`",
        proto::DEFAULT_SHOP
    );
    Ok(())
}

pub fn login(token: &str, server: Option<&str>) -> Result<()> {
    let server = server_of(server);
    let path = save(&server, token)?;
    let me: proto::Account = Client::open()?.get("account")?;
    println!("account {} on {server}, saved in {path}", me.id);
    Ok(())
}

pub fn account() -> Result<()> {
    let client = Client::open()?;
    let me: proto::Account = client.get("account")?;
    println!("account  {}", me.id);
    println!("server   {}", client.server);
    println!(
        "balance  {}{}",
        euros(me.balance_cents),
        if me.held_cents > 0 {
            format!(" ({} held by running jobs)", euros(me.held_cents))
        } else {
            String::new()
        }
    );
    println!("runners  `gcad remote runners` lists them and their prices");
    println!(
        "top up   {}",
        proto::shop_or_default(me.shop_url.as_deref())
    );
    Ok(())
}

pub fn jobs() -> Result<()> {
    let list: proto::Jobs = Client::open()?.get("jobs")?;
    if list.jobs.is_empty() {
        println!("no jobs yet");
    }
    for job in list.jobs {
        println!(
            "{}  {:<10} {:<24} {:<12} {:>8} {:>7}  {}",
            job.id,
            job.state.name(),
            job.spec,
            job.runner.as_deref().unwrap_or("-"),
            job.seconds.map(duration).unwrap_or_default(),
            job.charged_cents.map(euros).unwrap_or_default(),
            job.error.as_deref().unwrap_or_default()
        );
    }
    Ok(())
}

pub fn hold_cents(minutes: u64, price_cents_per_hour: u64) -> i64 {
    (minutes * price_cents_per_hour).div_ceil(60) as i64
}

pub fn has_account() -> bool {
    std::env::var_os("GCAD_SIMS_TOKEN").is_some() || saved().token.is_some()
}

pub fn cancel_job(id: &str) -> Result<Job> {
    Client::open()?.post(&format!("jobs/{id}/cancel"))
}

pub fn cancel(id: &str) -> Result<()> {
    let job = cancel_job(id)?;
    println!("{id} {}", job.state.name());
    Ok(())
}

#[derive(Clone, Default)]
pub struct Overview {
    pub server: String,
    pub signed_in: bool,
    pub account: Option<proto::Account>,
    pub jobs: Vec<Job>,
    pub runners: Vec<proto::Runner>,
    pub versions: Vec<String>,
    pub queued: i64,
    pub shop_url: Option<String>,
    pub error: Option<String>,
}

impl Overview {
    pub fn shop(&self) -> String {
        let given = self
            .account
            .as_ref()
            .and_then(|a| a.shop_url.as_deref())
            .or(self.shop_url.as_deref());
        proto::shop_or_default(given).to_string()
    }

    pub fn build() -> &'static str {
        gcad_version::BUILD
    }

    pub fn known_on_this_build(&self) -> usize {
        self.runners
            .iter()
            .filter(|r| proto::same_line(&r.version, Self::build()))
            .count()
    }

    pub fn online_on_this_build(&self) -> Vec<&proto::Runner> {
        self.runners
            .iter()
            .filter(|r| r.online && proto::same_line(&r.version, Self::build()))
            .collect()
    }

    pub fn cheapest(&self) -> Option<i64> {
        self.online_on_this_build()
            .iter()
            .map(|r| r.price_cents_per_hour)
            .min()
    }

    pub fn priciest(&self) -> Option<i64> {
        proto::default_price(
            self.runners
                .iter()
                .filter(|r| proto::same_line(&r.version, Self::build())),
        )
    }

    pub fn active(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(|j| j.state.active())
    }
}

pub fn overview() -> Overview {
    let server = server_of(None);
    let mut out = Overview {
        server: server.clone(),
        ..Default::default()
    };
    match status_at(&server) {
        Ok(status) => {
            out.runners = status.runners;
            out.versions = status.versions;
            out.queued = status.queued;
            out.shop_url = status.shop_url;
        }
        Err(error) => out.error = Some(format!("{error:#}")),
    }
    if let Ok(client) = Client::open() {
        out.signed_in = true;
        match client.get::<proto::Account>("account") {
            Ok(account) => out.account = Some(account),
            Err(error) => out.error = out.error.take().or(Some(format!("{error:#}"))),
        }
        match client.get::<proto::Jobs>("jobs") {
            Ok(list) => {
                out.jobs = list.jobs;
                out.jobs.sort_by_key(|j| std::cmp::Reverse(j.created_at));
            }
            Err(error) => out.error = out.error.take().or(Some(format!("{error:#}"))),
        }
    }
    out
}

fn hash_of(name: &str, stamp: &[(String, String)]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    for (file, hash) in stamp {
        hasher.update([0]);
        hasher.update(file.as_bytes());
        hasher.update([0]);
        hasher.update(hash.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub struct Limits {
    pub minutes: u64,
    pub price_cents: Option<u64>,
}

pub fn simulate(
    file: &Path,
    vars: &[(String, f64)],
    limits: &Limits,
    build: impl FnOnce() -> Result<crate::model::Run>,
) -> Result<()> {
    let client = Client::open()?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .context("the spec has no file name")?;
    let stamp = crate::sim::stamp(file, vars);
    let hash = hash_of(&name, &stamp);
    let found: proto::Jobs = client.get(&format!("jobs?hash={hash}"))?;
    let fresh_here = crate::sim::stale(file, vars).is_none();
    let existing = found.jobs.into_iter().find(|j| match j.state {
        JobState::Succeeded => !fresh_here,
        state => state.active(),
    });
    let job = match existing {
        Some(job) => {
            tracing::info!(job = %job.id, state = job.state.name(), "picking up job");
            job
        }
        None => submit(
            &client,
            file,
            Submit {
                spec: name,
                version: gcad_version::BUILD.to_string(),
                hash,
                max_seconds: limits.minutes * 60,
                max_price: None,
                vars: vars.to_vec(),
            },
            &stamp,
            limits,
            build,
        )?,
    };
    let done = wait(&client, &job.id)?;
    finish(&client, file, &done)
}

fn submit(
    client: &Client,
    file: &Path,
    mut submit: Submit,
    stamp: &[(String, String)],
    limits: &Limits,
    build: impl FnOnce() -> Result<crate::model::Run>,
) -> Result<Job> {
    let price = ready(client, limits)?;
    submit.max_price = Some(price as i64);
    submit.check().map_err(|e| anyhow!(e))?;
    let run = build()?;
    let spec = crate::sim::spec(&run.model).context("a .gsim file runs as a simulation")?;
    let packed = crate::sim::job::pack(spec, stamp.to_vec())?;
    tracing::info!(file = %file.display(), kilobytes = packed.len().div_ceil(1024), server = %client.server, "sending job");
    let job: Job = read(
        client
            .agent
            .post(&client.url(&format!("jobs?{}", submit.query())))
            .set("Authorization", &format!("Bearer {}", client.token))
            .set("Content-Type", "application/gzip")
            .send_bytes(&packed)
            .map_err(explain)?,
    )?;
    let cost = if price == 0 {
        format!("runs free for up to {} minutes", limits.minutes)
    } else {
        format!(
            "holds {} for up to {} minutes at up to {} an hour",
            euros(job.held_cents),
            limits.minutes,
            euros(price as i64)
        )
    };
    eprintln!(
        "job {} {cost}; if this stops, rerun the same command to pick it up, or `gcad remote cancel {}`",
        job.id, job.id
    );
    Ok(job)
}

fn ready(client: &Client, limits: &Limits) -> Result<u64> {
    let version = gcad_version::BUILD;
    let status = status_at(&client.server)?;
    let able: Vec<&proto::Runner> = status
        .runners
        .iter()
        .filter(|r| proto::same_line(&r.version, version))
        .collect();
    if able.is_empty() {
        bail!(
            "no remote runner runs gcad {}{}",
            proto::line_label(version),
            if status.versions.is_empty() {
                String::new()
            } else {
                format!(" (they run {})", status.versions.join(", "))
            }
        );
    }
    let price_of = |r: &&proto::Runner| r.price_cents_per_hour.max(0) as u64;
    let cheapest = able.iter().map(price_of).min().unwrap_or(0);
    let price = match limits.price_cents {
        Some(cap) if cap < cheapest => bail!(
            "the cheapest runner on gcad {} asks {} an hour, above --max-price {}; `gcad remote runners` lists them",
            proto::line_label(version),
            euros(cheapest as i64),
            euros(cap as i64)
        ),
        Some(cap) => cap,
        None => proto::default_price(able.iter().copied())
            .unwrap_or(0)
            .max(0) as u64,
    };
    let me: proto::Account = client.get("account")?;
    let hold = hold_cents(limits.minutes, price);
    if me.balance_cents < hold {
        bail!(
            "a {} minute run at up to {} an hour holds {}, the balance is {}; top up at {} with account id {}, or lower --max-minutes or --max-price",
            limits.minutes,
            euros(price as i64),
            euros(hold),
            euros(me.balance_cents),
            proto::shop_or_default(me.shop_url.as_deref()),
            me.id
        );
    }
    Ok(price)
}

pub fn runners() -> Result<()> {
    let status = status_at(&server_of(None))?;
    if status.runners.is_empty() {
        println!("no runner has been seen in the last day");
    }
    let number = |value: Option<f64>, unit: &str| {
        value
            .map(|v| format!("{v} {unit}"))
            .unwrap_or_else(|| "-".into())
    };
    for runner in &status.runners {
        let info = &runner.info;
        println!(
            "{:<12} {:<9} gcad {}  {}{}",
            runner.name,
            proto::price_label(runner.price_cents_per_hour),
            runner.version,
            match (runner.online, runner.busy) {
                (true, true) => "busy",
                (true, false) => "idle",
                _ => "offline",
            },
            if info.sandbox == Some(false) {
                ", not sandboxed"
            } else {
                ""
            }
        );
        println!(
            "             {}, {} FP32, {}, {} video memory ({} free)",
            info.gpu.as_deref().unwrap_or("no GPU"),
            number(info.tflops, "TFLOPS"),
            number(info.bandwidth_gbs, "GB/s"),
            number(info.vram_gb, "GB"),
            number(info.vram_free_gb, "GB")
        );
        println!(
            "             {}, {} threads, {} RAM",
            info.cpu.as_deref().unwrap_or("unknown CPU"),
            info.threads
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".into()),
            number(info.ram_gb, "GB")
        );
    }
    println!("{} queued", status.queued);
    Ok(())
}

fn wait(client: &Client, id: &str) -> Result<Job> {
    use std::io::{IsTerminal, Write};
    let terminal = std::io::stderr().is_terminal();
    let mut shown = String::new();
    loop {
        let job: Job = client.get(&format!("jobs/{id}"))?;
        let (key, line) = match job.state {
            JobState::Queued => {
                let line = format!("queued, {} ahead", job.queue_position.unwrap_or(0));
                (line.clone(), line)
            }
            JobState::Running | JobState::Cancelling => {
                let progress = job.progress.as_deref().unwrap_or("starting");
                let state = job.state.name();
                (
                    format!("{state} {progress}"),
                    format!(
                        "{} {state} {}: {progress}",
                        job.runner.as_deref().unwrap_or("-"),
                        duration(job.seconds.unwrap_or(0.0))
                    ),
                )
            }
            _ => {
                if terminal {
                    eprint!("\r\x1b[2K");
                }
                return Ok(job);
            }
        };
        if terminal {
            let shown_line: String = line.chars().take(200).collect();
            eprint!("\r\x1b[2K{shown_line}");
            let _ = std::io::stderr().flush();
        } else if key != shown {
            eprintln!("{line}");
        }
        shown = key;
        std::thread::sleep(POLL);
    }
}

fn finish(client: &Client, file: &Path, job: &Job) -> Result<()> {
    let has = |name: &str| job.files.iter().any(|f| f == name);
    let mut wrote = None;
    if has("result.bin.gz") {
        let out = crate::sim::result_path(file);
        let packed = client.download(&job.id, "result.bin.gz")?;
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut bytes)
            .context("unpacking the result")?;
        std::fs::write(&out, bytes)?;
        let frames = crate::sim::movie_path(file);
        if has("frames.bin") {
            std::fs::write(&frames, client.download(&job.id, "frames.bin")?)?;
        } else if frames.is_file() {
            std::fs::remove_file(&frames)?;
        }
        wrote = Some(out);
    }
    if has("stdout.txt") {
        print!(
            "{}",
            String::from_utf8_lossy(&client.download(&job.id, "stdout.txt")?)
        );
    }
    tracing::info!(
        job = %job.id,
        runner = job.runner.as_deref().unwrap_or("-"),
        "{} ({}) in {}, charged {}",
        job.state.name(),
        proto::price_label(job.price_cents_per_hour),
        duration(job.seconds.unwrap_or(0.0)),
        euros(job.charged_cents.unwrap_or(0))
    );
    if let Some(out) = &wrote {
        println!("wrote {}", out.display());
    }
    match job.state {
        JobState::Succeeded => Ok(()),
        JobState::Cancelled => bail!("job {} was cancelled", job.id),
        _ => bail!(
            "{}",
            job.error.as_deref().unwrap_or("the remote run failed")
        ),
    }
}

pub fn run_job(job: &Path, out: &Path) -> Result<()> {
    let bytes = std::fs::read(job).with_context(|| format!("reading {}", job.display()))?;
    let unpacked = crate::sim::job::unpack(&bytes)?;
    let outcome = crate::sim::simulate(&unpacked.spec)?;
    let spec_path = out.join("result.gsim");
    crate::sim::write(&spec_path, &outcome, &unpacked.stamp)?;
    std::fs::rename(crate::sim::result_path(&spec_path), out.join("result.bin"))?;
    let frames = crate::sim::movie_path(&spec_path);
    if frames.is_file() {
        std::fs::rename(&frames, out.join("frames.bin"))?;
    }
    print!("{}", outcome.table());
    let failed = outcome.failed();
    if !failed.is_empty() {
        bail!("expectation not met: {}", failed.join("; "));
    }
    Ok(())
}
