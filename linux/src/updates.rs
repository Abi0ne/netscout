//! Self-update from the GitHub releases of the repo, like the macOS app's
//! `Updater`.
//!
//! A release is the tag `v<version>` with the package attached as
//! `netscout_<version>_<arch>.deb` (scripts/release.sh publishes both). The
//! app checks the latest release at launch and every six hours. Installing
//! downloads the package, checks it against the SHA-256 GitHub publishes for
//! it and that it holds NetScout at the announced version, then has a root
//! helper install it with apt (`netscout --install-update`, through pkexec:
//! the password is asked each time) and restarts the app.
//!
//! The helper trusts nothing in the user's folders: it checks its own copy of
//! the package, which only root can change.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{config, labels};

const REPOSITORY: &str = "Abi0ne/netscout";
const PROGRAM: &str = "/usr/bin/netscout";
const CHECK_INTERVAL_SECONDS: u32 = 6 * 3600;
const MAX_PACKAGE_BYTES: u64 = 200 * 1024 * 1024;
/// Where the root helper keeps the copy it checks and installs.
const ROOT_COPY_DIR: &str = "/var/cache/netscout-update";

const GROUP: &str = "updates";
const KEY: &str = "automatic";

/// Start the (new) program again once this one has closed.
static RESTART: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release's page, with what is new.
    pub page: String,
    asset: String,
    sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading,
    Installing,
    /// Installed; the running app is still the old one.
    Installed(String),
    Failed(String),
}

enum InstallError {
    /// The password dialog was dismissed.
    Declined,
    Failed(String),
}

pub struct Updater {
    state: RefCell<State>,
    /// When GitHub last answered a check (epoch ms).
    last_check: Cell<Option<i64>>,
    /// Called at each change; one that returns false is dropped.
    listeners: RefCell<Vec<Box<dyn Fn() -> bool>>>,
    /// The version whose password dialog was dismissed: automatic updates do
    /// not ask for it again until the next launch.
    declined: RefCell<Option<String>>,
    auto_running: Cell<bool>,
    /// A scan is running or a dialog is open: a restart would interrupt it.
    busy: Box<dyn Fn() -> bool>,
    /// Close the window (it may ask about unsaved notes, and stay).
    close: Box<dyn Fn()>,
}

impl Updater {
    pub fn new(busy: Box<dyn Fn() -> bool>, close: Box<dyn Fn()>) -> Rc<Updater> {
        Rc::new(Updater {
            state: RefCell::new(State::Idle),
            last_check: Cell::new(None),
            listeners: RefCell::default(),
            declined: RefCell::default(),
            auto_running: Cell::new(false),
            busy,
            close,
        })
    }

    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    fn set_state(&self, state: State) {
        crate::debug_log(&format!("update: {state:?}"));
        self.state.replace(state);
        // Taken out meanwhile: a listener may add another.
        let mut listeners = self.listeners.take();
        listeners.retain(|f| f());
        listeners.append(&mut self.listeners.borrow_mut());
        self.listeners.replace(listeners);
    }

    /// Keep `widget` up to date with `refresh`, now and at each change.
    fn follow<W: IsA<gtk::Widget>>(
        self: &Rc<Self>,
        widget: &W,
        refresh: impl Fn(&Rc<Updater>, &W) + 'static,
    ) {
        refresh(self, widget);
        let (weak, widget) = (Rc::downgrade(self), widget.downgrade());
        self.listeners.borrow_mut().push(Box::new(move || {
            let (Some(this), Some(widget)) = (weak.upgrade(), widget.upgrade()) else {
                return false;
            };
            refresh(&this, &widget);
            true
        }));
    }

    /// Check now and then periodically, for the window's whole life; with
    /// automatic updates on, install what is found.
    pub fn run_periodic_checks(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            loop {
                let Some(this) = weak.upgrade() else { break };
                this.check(true).await;
                this.install_if_automatic().await;
                drop(this);
                glib::timeout_future_seconds(CHECK_INTERVAL_SECONDS).await;
            }
        });
    }

    pub fn check_now(self: &Rc<Self>) {
        let this = self.clone();
        glib::spawn_future_local(async move { this.check(false).await });
    }

    fn set_automatic(self: &Rc<Self>, on: bool) {
        config::set(GROUP, KEY, if on { "true" } else { "false" });
        if on {
            self.declined.replace(None);
            let this = self.clone();
            glib::spawn_future_local(async move { this.install_if_automatic().await });
        }
    }

    /// `quiet` keeps errors out of the UI (the automatic check, possibly
    /// offline).
    async fn check(&self, quiet: bool) {
        if !matches!(
            self.state(),
            State::Idle | State::UpToDate | State::Available(_) | State::Failed(_)
        ) {
            return;
        }
        self.set_state(State::Checking);
        let found = latest_release().await;
        if found.is_ok() {
            self.last_check
                .set(Some(glib::real_time() / 1000));
        }
        self.set_state(match found {
            Ok(Some(r)) if is_newer(&r.version, netscout_core::VERSION) => State::Available(r),
            Ok(_) => State::UpToDate,
            Err(e) => {
                crate::debug_log(&format!("update check failed: {e}"));
                if quiet {
                    State::Idle
                } else {
                    State::Failed(format!("Controllo aggiornamenti non riuscito: {e}"))
                }
            }
        });
    }

    async fn install_if_automatic(&self) {
        if !automatic() || !can_install() || self.auto_running.replace(true) {
            return;
        }
        while automatic() && matches!(self.state(), State::Available(_)) && (self.busy)() {
            glib::timeout_future_seconds(10).await;
        }
        if let State::Available(release) = self.state() {
            let declined = self.declined.borrow().as_ref() == Some(&release.version);
            if automatic() && !declined {
                self.install(release).await;
            }
        }
        self.auto_running.set(false);
    }

    fn install_now(self: &Rc<Self>, release: Release) {
        let this = self.clone();
        glib::spawn_future_local(async move { this.install(release).await });
    }

    /// Download `release`, check it, install it and restart.
    async fn install(&self, release: Release) {
        if !matches!(self.state(), State::Available(_)) {
            return;
        }
        self.set_state(State::Downloading);
        let dir = download_dir();
        let result = match download(&release, &dir).await {
            Ok(package) => {
                self.set_state(State::Installing);
                run_helper(&package, &release).await
            }
            Err(e) => Err(InstallError::Failed(e)),
        };
        let _ = std::fs::remove_dir_all(&dir);
        match result {
            Ok(()) => {
                self.set_state(State::Installed(release.version));
                while (self.busy)() {
                    glib::timeout_future_seconds(2).await;
                }
                self.restart();
            }
            Err(InstallError::Declined) => {
                self.declined.replace(Some(release.version.clone()));
                self.set_state(State::Available(release));
            }
            Err(InstallError::Failed(e)) => {
                self.set_state(State::Failed(format!("Aggiornamento non riuscito: {e}")));
            }
        }
    }

    fn restart(&self) {
        RESTART.store(true, Ordering::Relaxed);
        (self.close)();
    }
}

/// The window stays open after all (unsaved notes).
pub fn cancel_restart() {
    RESTART.store(false, Ordering::Relaxed);
}

/// At the very end of `main`: become the version just installed.
pub fn restart_if_wanted() {
    if RESTART.load(Ordering::Relaxed) {
        use std::os::unix::process::CommandExt;
        let e = Command::new(PROGRAM).exec();
        eprintln!("netscout: {e}");
    }
}

/// Install new versions without waiting for a click; off until the user
/// turns it on.
fn automatic() -> bool {
    config::get(GROUP, KEY).as_deref() == Some("true")
}

/// Only the installed package updates itself (not `cargo run`, nor a copy
/// from another kind of package).
fn can_install() -> bool {
    // The link reads "/usr/bin/netscout (deleted)" once it is replaced.
    let ours = std::fs::read_link("/proc/self/exe")
        .is_ok_and(|p| p.to_string_lossy().trim_end_matches(" (deleted)") == PROGRAM);
    ours && Path::new("/var/lib/dpkg/info/netscout.list").exists()
        && Path::new("/usr/bin/apt-get").exists()
}

// ---------------------------------------------------------------------------
// GitHub
// ---------------------------------------------------------------------------

/// Run a program without blocking the UI: exit status, stdout, stderr.
async fn run(argv: &[&OsStr]) -> Result<(i32, String, String), String> {
    let name = argv[0].to_string_lossy().into_owned();
    let process = gio::Subprocess::newv(
        argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|_| format!("manca il programma {name}: installa il pacchetto {name}."))?;
    let (out, err) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.to_string())?;
    let status = if process.has_exited() {
        process.exit_status()
    } else {
        -1
    };
    Ok((
        status,
        out.unwrap_or_default().to_string(),
        err.unwrap_or_default().trim().to_string(),
    ))
}

/// curl, over HTTPS only (redirects too).
async fn curl(args: &[&OsStr]) -> Result<String, String> {
    let agent = format!("NetScout/{}", netscout_core::VERSION);
    let common = [
        "curl",
        "-q",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "15",
        "--user-agent",
        &agent,
    ];
    let argv: Vec<&OsStr> = common
        .iter()
        .map(OsStr::new)
        .chain(args.iter().copied())
        .collect();
    match run(&argv).await? {
        (0, out, _) => Ok(out),
        (6 | 7 | 28, _, _) => Err("GitHub non è raggiungibile.".into()),
        (_, _, err) => Err(err.trim_start_matches("curl: ").to_string()),
    }
}

/// The latest published release that carries the package, if any.
async fn latest_release() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let args = [
        "--max-time",
        "30",
        "--header",
        "Accept: application/vnd.github+json",
        "--write-out",
        "\n%{http_code}",
        &url,
    ];
    let out = curl(&args.map(OsStr::new)).await?;
    let (body, status) = out.rsplit_once('\n').unwrap_or(("", &out));
    match status {
        "200" => parse_release(body, deb_arch()),
        "404" => Ok(None), // no release yet
        _ => Err(format!("GitHub ha risposto {status}.")),
    }
}

/// Debian's name of this machine's architecture.
fn deb_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

fn parse_release(json: &str, arch: &str) -> Result<Option<Release>, String> {
    let unexpected = || "risposta di GitHub non riconosciuta.".to_string();
    let json: serde_json::Value = serde_json::from_str(json).map_err(|_| unexpected())?;
    if json["draft"] == true || json["prerelease"] == true {
        return Ok(None);
    }
    let tag = json["tag_name"].as_str().ok_or_else(unexpected)?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    if !is_version(version) {
        return Err(unexpected());
    }
    let name = format!("netscout_{version}_{arch}.deb");
    let Some(asset) = json["assets"]
        .as_array()
        .and_then(|all| all.iter().find(|a| a["name"] == name.as_str()))
    else {
        return Ok(None);
    };
    let ours = format!("https://github.com/{REPOSITORY}/");
    let url = |v: &serde_json::Value| {
        v.as_str()
            .filter(|u| u.starts_with(&ours))
            .map(str::to_string)
            .ok_or_else(unexpected)
    };
    Ok(Some(Release {
        version: version.to_string(),
        page: url(&json["html_url"])?,
        asset: url(&asset["browser_download_url"])?,
        sha256: asset["digest"]
            .as_str()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|d| is_sha256(d))
            .ok_or("GitHub non indica l'impronta SHA-256 del pacchetto.")?
            .to_lowercase(),
    }))
}

/// Digits and dots only ("1.0.8").
fn is_version(text: &str) -> bool {
    text.split('.')
        .all(|n| !n.is_empty() && n.len() < 10 && n.bytes().all(|b| b.is_ascii_digit()))
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// "0.10.0" > "0.9.1"; missing components count as 0.
fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    let (mut a, mut b) = (parse(candidate), parse(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

// ---------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------

fn download_dir() -> PathBuf {
    glib::user_cache_dir().join("netscout").join("update")
}

/// Download the package to `dir` and check it.
async fn download(release: &Release, dir: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let package = dir.join("netscout.deb");
    let max = MAX_PACKAGE_BYTES.to_string();
    curl(&[
        OsStr::new("--fail"),
        OsStr::new("--max-time"),
        OsStr::new("900"),
        OsStr::new("--max-filesize"),
        OsStr::new(&max),
        OsStr::new("--output"),
        package.as_os_str(),
        OsStr::new(&release.asset),
    ])
    .await?;
    let (path, release) = (package.clone(), release.clone());
    gio::spawn_blocking(move || check_package(&path, &release.sha256, &release.version))
        .await
        .map_err(|_| "controllo del pacchetto interrotto.".to_string())??;
    Ok(package)
}

/// The package is the one announced: same content, NetScout, same version.
fn check_package(path: &Path, sha256: &str, version: &str) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).ok_or("SHA-256 mancante.")?;
    let mut buffer = vec![0; 1 << 16];
    loop {
        match file.read(&mut buffer).map_err(|e| e.to_string())? {
            0 => break,
            n => sum.update(&buffer[..n]),
        }
    }
    if sum.string().as_deref() != Some(sha256) {
        return Err("il file scaricato non corrisponde a quello pubblicato su GitHub.".into());
    }
    let field = |name: &str| -> Result<String, String> {
        let out = Command::new("/usr/bin/dpkg-deb")
            .arg("--field")
            .arg(path)
            .arg(name)
            .output()
            .map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    if field("Package")? != "netscout" {
        return Err("il file scaricato non contiene NetScout.".into());
    }
    let found = field("Version")?;
    if found != version {
        return Err(format!(
            "il pacchetto contiene la versione {found}, non quella annunciata."
        ));
    }
    Ok(())
}

async fn run_helper(package: &Path, release: &Release) -> Result<(), InstallError> {
    let argv = [
        OsStr::new("pkexec"),
        OsStr::new("--disable-internal-agent"),
        OsStr::new(PROGRAM),
        OsStr::new("--install-update"),
        package.as_os_str(),
        OsStr::new(&release.sha256),
        OsStr::new(&release.version),
    ];
    match run(&argv).await.map_err(InstallError::Failed)? {
        (0, _, _) => Ok(()),
        (126, _, _) => Err(InstallError::Declined),
        (127, _, err) => {
            crate::debug_log(&format!("pkexec: {err}"));
            Err(InstallError::Failed(
                "autorizzazione di amministratore non ottenuta.".into(),
            ))
        }
        (_, _, err) => Err(InstallError::Failed(
            err.lines().last().unwrap_or("errore sconosciuto.").into(),
        )),
    }
}

/// `netscout --install-update <package> <sha256> <version>`, as root.
pub fn helper_main(args: &[String]) -> u8 {
    match install_as_root(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn install_as_root(args: &[String]) -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::DirBuilderExt;
    let [package, sha256, version] = args else {
        return Err("parametri non validi.".into());
    };
    if !is_sha256(sha256) || !is_version(version) {
        return Err("parametri non validi.".into());
    }
    if !is_newer(version, netscout_core::VERSION) {
        return Err(format!(
            "la versione {version} non è più recente di quella installata."
        ));
    }
    // SAFETY: no arguments, cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return Err("servono i privilegi di amministratore.".into());
    }

    // The copy is root's: what is checked is what gets installed.
    let dir = Path::new(ROOT_COPY_DIR);
    let _ = std::fs::remove_dir_all(dir);
    std::fs::DirBuilder::new()
        .mode(0o755)
        .create(dir)
        .map_err(|e| format!("{ROOT_COPY_DIR}: {e}"))?;
    let result = (|| {
        let copy = dir.join("netscout.deb");
        let source = std::fs::File::open(package).map_err(|e| e.to_string())?;
        if !source.metadata().is_ok_and(|m| m.is_file()) {
            return Err("il pacchetto non è un file.".to_string());
        }
        let mut to = std::fs::File::create(&copy).map_err(|e| e.to_string())?;
        std::io::copy(&mut source.take(MAX_PACKAGE_BYTES), &mut to).map_err(|e| e.to_string())?;
        drop(to);
        check_package(&copy, sha256, version)?;
        let out = Command::new("/usr/bin/apt-get")
            .args(["install", "-y", "--no-remove"])
            .args(["-o", "DPkg::Lock::Timeout=60"])
            .arg(&copy)
            .env("DEBIAN_FRONTEND", "noninteractive")
            .env("LC_ALL", "C.UTF-8")
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let reason = err.lines().find_map(|l| l.strip_prefix("E: "));
        Err(format!("apt: {}", reason.unwrap_or("installazione fallita.")))
    })();
    let _ = std::fs::remove_dir_all(dir);
    result
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

fn open_page(from: &impl IsA<gtk::Widget>, url: &str) {
    let window = from.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
}

fn button(label: &str, class: &str, clicked: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.set_valign(gtk::Align::Center);
    b.add_css_class(class);
    b.connect_clicked(clicked);
    b
}

/// The buttons of the current state: What's new, Update and restart, …
fn action_buttons(updater: &Rc<Updater>) -> Vec<gtk::Button> {
    let this = updater.clone();
    match updater.state() {
        State::Available(release) => {
            let page = release.page.clone();
            let news = button("Novità", "flat", move |b| open_page(b, &page));
            // A copy that cannot replace itself is updated from the page.
            let mut buttons = vec![news];
            if can_install() {
                buttons.push(button("Aggiorna e riavvia", "suggested-action", move |_| {
                    this.install_now(release.clone())
                }));
            }
            buttons
        }
        State::Installed(_) => vec![button("Riavvia ora", "suggested-action", move |_| {
            this.restart()
        })],
        State::Failed(_) => vec![button("Riprova", "flat", move |_| this.check_now())],
        _ => Vec::new(),
    }
}

/// The current state in words, with its icon and colour.
fn describe(state: &State) -> (String, Option<&'static str>, &'static str) {
    match state {
        State::Idle => ("—".into(), None, "dim-label"),
        State::Checking => ("Controllo aggiornamenti…".into(), None, "dim-label"),
        State::UpToDate => (
            "Hai l'ultima versione".into(),
            Some("netscout-check-circle-symbolic"),
            "dim-label",
        ),
        State::Available(r) => (
            format!("Disponibile la versione {}", r.version),
            Some("netscout-arrow-down-circle-fill-symbolic"),
            "accent",
        ),
        State::Downloading => ("Scarico l'aggiornamento…".into(), None, "dim-label"),
        State::Installing => ("Installo l'aggiornamento…".into(), None, "dim-label"),
        State::Installed(v) => (
            format!("Versione {v} installata: riavvia NetScout per usarla"),
            Some("netscout-check-circle-fill-symbolic"),
            "success",
        ),
        State::Failed(e) => (e.clone(), Some("netscout-warning-fill-symbolic"), "warning"),
    }
}

fn is_working(state: &State) -> bool {
    matches!(
        state,
        State::Checking | State::Downloading | State::Installing
    )
}

/// The update on offer, at the right end of the status bar.
pub fn status_widget(updater: &Rc<Updater>) -> gtk::Widget {
    let area = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    area.add_css_class("update-status");
    area.set_hexpand(true);
    area.set_halign(gtk::Align::End);
    updater.follow(&area, |updater, area| {
        while let Some(child) = area.first_child() {
            area.remove(&child);
        }
        let state = updater.state();
        area.set_visible(state != State::Idle);
        let (text, icon, class) = describe(&state);
        if is_working(&state) {
            area.append(&adw::Spinner::new());
        }
        if let Some(icon) = icon {
            let image = gtk::Image::from_icon_name(icon);
            image.add_css_class(class);
            area.append(&image);
        }
        let label = gtk::Label::new(Some(&text));
        label.add_css_class("caption");
        label.add_css_class(class);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_tooltip_text(Some(&text));
        area.append(&label);
        for b in action_buttons(updater) {
            area.append(&b);
        }
    });
    area.upcast()
}

/// Preferenze → Aggiornamento.
pub fn settings_page(updater: &Rc<Updater>) -> adw::PreferencesPage {
    let toggle = adw::SwitchRow::builder()
        .title("Aggiornamenti automatici")
        .subtitle("Quando su GitHub esce una nuova versione, NetScout la scarica, la verifica, chiede la password di amministratore per installarla e si riavvia aggiornato (dopo aver finito la scansione in corso). Il controllo avviene all'apertura e poi ogni 6 ore.")
        .active(automatic())
        .sensitive(can_install())
        .build();
    let weak = Rc::downgrade(updater);
    toggle.connect_active_notify(move |t| {
        if let Some(updater) = weak.upgrade() {
            updater.set_automatic(t.is_active());
        }
    });
    let options = adw::PreferencesGroup::new();
    options.add(&toggle);
    if !can_install() {
        options.set_description(Some("Questa copia di NetScout non può aggiornarsi da sola: installa il pacchetto .deb per usare gli aggiornamenti."));
    }

    let row = |title: &str| {
        adw::ActionRow::builder()
            .title(title)
            .use_markup(false)
            .css_classes(["property"])
            .build()
    };
    let version = row("Versione installata");
    version.set_subtitle(netscout_core::VERSION);
    let checked = row("Ultimo controllo");
    updater.follow(&checked, |updater, row| {
        let time = updater.last_check.get();
        row.set_subtitle(&time.map_or("—".into(), |t| labels::format_time(t, true)));
    });
    let status = row("Stato");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    status.add_suffix(&buttons);
    updater.follow(&status, move |updater, row| {
        while let Some(child) = buttons.first_child() {
            buttons.remove(&child);
        }
        let state = updater.state();
        row.set_subtitle(&describe(&state).0);
        if is_working(&state) {
            buttons.append(&adw::Spinner::new());
            return;
        }
        let mut actions = action_buttons(updater);
        if matches!(state, State::Idle | State::UpToDate) {
            let this = updater.clone();
            actions.push(button("Cerca aggiornamenti", "flat", move |_| {
                this.check_now()
            }));
        }
        for b in actions {
            buttons.append(&b);
        }
    });
    let info = adw::PreferencesGroup::new();
    info.add(&version);
    info.add(&checked);
    info.add(&status);

    let page = adw::PreferencesPage::builder()
        .title("Aggiornamento")
        .icon_name("netscout-refresh-symbolic")
        .build();
    page.add(&options);
    page.add(&info);
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "51c1bacb51c1bacb51c1bacb51c1bacb51c1bacb51c1bacb51c1bacb51c1bacb";

    fn json(tag: &str, asset: &str, digest: &str) -> String {
        let base = "https://github.com/Abi0ne/netscout/releases";
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"html_url":"{base}/tag/{tag}",
            "assets":[{{"name":"NetScout.zip","browser_download_url":"{base}/x"}},
            {{"name":"{asset}","digest":"{digest}","browser_download_url":"{base}/download/{tag}/{asset}"}}]}}"#
        )
    }

    #[test]
    fn versions() {
        assert!(is_newer("0.10.0", "0.9.1"));
        assert!(is_newer("1.0.8", "1.0.7"));
        assert!(is_newer("1.1", "1.0.9"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("1.0.6", "1.0.7"));
        assert!(is_version("1.0.8"));
        for bad in ["", "1..2", "1.0-1", "1.0;rm", "-o"] {
            assert!(!is_version(bad), "{bad}");
        }
    }

    #[test]
    fn release_with_package() {
        let digest = format!("sha256:{SHA}");
        let r = parse_release(&json("v1.0.8", "netscout_1.0.8_amd64.deb", &digest), "amd64");
        let r = r.unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.sha256.as_str()), ("1.0.8", SHA));
        assert!(r.asset.ends_with("/v1.0.8/netscout_1.0.8_amd64.deb"));
    }

    #[test]
    fn release_without_usable_package() {
        let digest = format!("sha256:{SHA}");
        // macOS only, or another architecture: nothing for this machine.
        let other = json("v1.0.8", "netscout_1.0.8_arm64.deb", &digest);
        assert_eq!(parse_release(&other, "amd64"), Ok(None));
        // No checksum, a package elsewhere, or not a release at all: refused.
        let name = "netscout_1.0.8_amd64.deb";
        assert!(parse_release(&json("v1.0.8", name, ""), "amd64").is_err());
        let elsewhere = json("v1.0.8", name, &digest).replace("github.com", "example.com");
        assert!(parse_release(&elsewhere, "amd64").is_err());
        assert!(parse_release("{}", "amd64").is_err());
    }

    #[test]
    fn helper_refuses_bad_requests() {
        let run = |a: [&str; 3]| install_as_root(&a.map(String::from));
        assert!(run(["/x", "abc", "99.0.0"]).is_err());
        assert!(run(["/x", SHA, "99.0;id"]).is_err());
        // Never a downgrade, nor the same version again.
        let same = run(["/x", SHA, netscout_core::VERSION]).unwrap_err();
        assert!(same.contains("non è più recente"));
    }
}
