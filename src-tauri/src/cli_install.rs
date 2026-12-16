/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! Installing a vendor CLI from the first-run brain choice, over cs-agent
//! `cli::install` (the methods, the pinned download, the run) and
//! `cli::discover` (every copy found, the usable one preferred). The stage's
//! `choose_brain` workflow asks the question, takes the user's trusted
//! click or shows the manual commands; this file only says where each
//! program stands, finds the plan and the manual commands (one table for
//! both), runs the plan, and checks the program again (path, version,
//! sign-in). No restart is needed: the CLI is run by the absolute path
//! discovery finds, and its status is re-probed.
use crate::{assistant, cli_brain::CliBrains, state::AppState};
use cs_agent::ProviderKind;
use cs_agent::cli::install::{self, InstallPlan, Method, Os, Prereqs, Vendor};
use cs_agent::cli::{Version, discover, signin};
use cs_server::{
    ApiError, ApiResult, BrainChoice, CliCheck, CliInstall, CliInstallPlan, CliManual, CliManualOs,
    CliPresence, CliSignIn, CliSignInMethod, CliSignInView, CliSignInWay, CliStale,
    CliTerminalColor, CliTerminalInput, CliTerminalOption, CliTerminalRun, CliTerminalView,
    CliUnpack,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

/// The setup cards' programs.
const SETUP_CLIS: [&str; 6] = [
    "claude-cli",
    "codex-cli",
    "agy-cli",
    "opencode-cli",
    "grok-cli",
    "copilot-cli",
];

fn home() -> ApiResult<PathBuf> {
    cs_agent::cli::platform::user_home()
        .ok_or_else(|| ApiError::unavailable("Home directory unavailable."))
}

fn kind_of(provider: &str) -> Option<ProviderKind> {
    ProviderKind::ALL
        .into_iter()
        .find(|k| k.is_cli() && k.as_str() == provider)
}

async fn configured(app: &AppHandle, provider: &str) -> Option<String> {
    let kind = kind_of(provider)?;
    app.state::<AppState>()
        .settings
        .lock()
        .await
        .assistant_providers
        .get(kind)
        .cli_path
        .clone()
        .filter(|p| !p.trim().is_empty())
}

async fn lang(app: &AppHandle) -> cs_lang::Lang {
    cs_lang::Lang::from_code(&assistant::language_of(
        &*app.state::<AppState>().settings.lock().await,
    ))
}

/// A copy that cannot be used, as the cards and steps describe it. A copy
/// that does not run still says its npm package's version, and counts as
/// old when that version is below the one the app needs.
fn stale(
    vendor: Vendor,
    path: &Path,
    reported: Option<String>,
    too_old: bool,
    untested: bool,
) -> CliStale {
    let minimum = vendor.kind().map(|k| k.minimum_version());
    let version = reported.or_else(|| discover::package_version(path));
    let old = too_old
        || matches!((version.as_deref().and_then(Version::find), minimum),
            (Some(v), Some(min)) if v < min);
    CliStale {
        path: path.display().to_string(),
        version,
        minimum: minimum.filter(|_| old).map(|m| m.to_string()),
        broken: !too_old && !untested,
        untested: vendor
            .kind()
            .map(|k| k.tested_series())
            .filter(|_| untested),
        uninstall: install::uninstall_hint(vendor, path),
    }
}

/// Where `provider`'s program stands (`force`: checked again now).
async fn presence(app: &AppHandle, provider: &str, force: bool) -> CliPresence {
    let (Some(vendor), Ok(home)) = (Vendor::for_choice(provider), home()) else {
        return CliPresence::Missing;
    };
    let path = configured(app, provider).await;
    if let Some(kind) = kind_of(provider)
        && vendor.kind().is_some()
    {
        let Some(st) = app
            .state::<CliBrains>()
            .status(kind, path.as_deref(), force)
            .await
        else {
            return CliPresence::Missing;
        };
        if st.usable {
            return CliPresence::Usable;
        }
        if st.problem.as_deref() == Some("cli-not-logged-in") {
            return CliPresence::NeedsSignIn;
        }
        return match st.path.as_deref().filter(|_| st.installed) {
            Some(p) => CliPresence::Unusable(stale(
                vendor,
                Path::new(p),
                st.version.clone(),
                st.problem.as_deref() == Some("cli-too-old"),
                st.problem.as_deref() == Some("cli-untested"),
            )),
            None => CliPresence::Missing,
        };
    }
    // A program the app does not check further (Grok): the first copy that
    // reports a version.
    let copies = match path.as_deref() {
        Some(p) => vendor.locate(&home, Some(p)).await.into_iter().collect(),
        None => vendor.candidates(&home),
    };
    for p in &copies {
        let version = reported_version(p).await;
        log::info!(
            "cli discovery: {} candidate {}: version {}",
            vendor.name(),
            p.display(),
            version.as_deref().unwrap_or("?")
        );
        if version.is_some() {
            return CliPresence::Usable;
        }
    }
    match copies.first() {
        Some(p) => CliPresence::Unusable(stale(vendor, p, None, false, false)),
        None => CliPresence::Missing,
    }
}

/// `<program> --version`, run with its own folder and the system's on PATH.
/// Windows: the system's PATH is the registry's (machine then user), since
/// an npm `.cmd` shim runs `node` from wherever Node's installer put it.
async fn reported_version(program: &Path) -> Option<String> {
    let mut dirs: Vec<PathBuf> = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    if cfg!(windows) {
        dirs.extend(cs_agent::cli::platform::registry_path());
    } else {
        dirs.extend(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from));
    }
    let mut cmd = tokio::process::Command::new(program);
    cmd.arg("--version")
        .env("PATH", std::env::join_paths(dirs).unwrap_or_default())
        .kill_on_drop(true);
    // A console program: no window flashes on Windows.
    cs_engine::children::no_window(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Version::find(&String::from_utf8_lossy(&out.stdout)).map(|v| v.to_string())
}

/// The setup cards' programs and what was found of each.
pub async fn clis(app: &AppHandle) -> Vec<(String, CliPresence)> {
    let mut out = Vec::new();
    for id in SETUP_CLIS {
        out.push((id.to_string(), presence(app, id, false).await));
    }
    out
}

/// The commands to install `vendor` by hand on this computer's OS only
/// (another system's commands are of no use here).
pub fn manual(vendor: Vendor) -> CliManual {
    let this = Os::current();
    CliManual {
        systems: vendor
            .manual_all(this)
            .into_iter()
            .filter(|(os, _)| *os == this)
            .map(|(os, commands)| CliManualOs {
                os: os.name().into(),
                this_computer: os == this,
                commands: commands
                    .into_iter()
                    .map(|c| (c.method.to_string(), c.line))
                    .collect(),
            })
            .collect(),
        docs: vendor.docs().into(),
        sign_in: vendor.sign_in_command().map(String::from),
    }
}

fn shown_plan(p: &InstallPlan) -> CliInstallPlan {
    CliInstallPlan {
        name: p.vendor.name().into(),
        method: p.method.name().into(),
        download: p.download.clone(),
        command: p.command.clone(),
        unpack: match &p.method {
            Method::Archive(a) => Some(CliUnpack {
                file: a.file.clone(),
                into: a.into.clone(),
            }),
            _ => None,
        },
        docs: p.docs.into(),
        skipped: p.skipped.clone(),
    }
}

/// Available automatic plans for `vendor`, with the login PATH they were
/// chosen with. On macOS, when both the primary method and Homebrew are
/// available, both are returned so the user can choose. Refused when the user
/// set a path in Settings: installing elsewhere would not change what the app
/// runs.
async fn find_plans(
    app: &AppHandle,
    choice: &BrainChoice,
    vendor: Vendor,
) -> ApiResult<(Vec<InstallPlan>, Vec<PathBuf>)> {
    if let Some(p) = configured(app, &choice.provider).await {
        return Err(ApiError::failed(cs_lang::tr!(
            lang(app).await,
            cli_install::BAD_PATH,
            path = p
        ))
        .for_user());
    }
    let home = home()?;
    let dirs = install::login_path(&home).await;
    let plans = vendor
        .plans(Os::current(), &Prereqs::find(&dirs))
        .map_err(ApiError::failed)?;
    Ok((plans, dirs))
}

/// Where `choice`'s program stands, checked again now.
pub async fn check(app: &AppHandle, choice: &BrainChoice) -> ApiResult<CliCheck> {
    let Some(vendor) = Vendor::for_choice(&choice.provider) else {
        return Ok(CliCheck::Ready);
    };
    let stale = match presence(app, &choice.provider, true).await {
        CliPresence::Usable => {
            // A program that is not a brain, with a command that says
            // whether it is signed in: signed out leads to its sign-in
            // (the precondition of anything the app does with it later).
            // An answer that concludes nothing is not a reason to ask.
            if vendor.kind().is_none() && signed_in(app, choice).await == Some(signin::SignedIn::No)
            {
                let l = lang(app).await;
                return Ok(CliCheck::SignIn(CliSignIn {
                    name: vendor.name().into(),
                    command: vendor.program().into(),
                    methods: shown_methods(vendor, l),
                    left: Some(cs_lang::tr!(
                        l,
                        app_brains::CLI_SIGNED_OUT_NOT_A_BRAIN_YET,
                        name = vendor.name()
                    )),
                    terminal: signin::terminal(vendor).is_some(),
                    setup: signin::terminal(vendor).is_some_and(|t| t.setup),
                }));
            }
            return Ok(CliCheck::Ready);
        }
        CliPresence::NeedsSignIn => {
            return Ok(match vendor.sign_in_command() {
                Some(cmd) => CliCheck::SignIn(CliSignIn {
                    name: vendor.name().into(),
                    command: cmd.into(),
                    methods: shown_methods(vendor, lang(app).await),
                    left: None,
                    terminal: signin::terminal(vendor).is_some(),
                    setup: signin::terminal(vendor).is_some_and(|t| t.setup),
                }),
                None => CliCheck::Ready,
            });
        }
        CliPresence::Unusable(s) => Some(s),
        CliPresence::Missing => None,
    };
    let (plan, alt_plan) = match find_plans(app, choice, vendor).await {
        Ok((plans, _)) => {
            let mut it = plans.into_iter();
            let primary = it.next().map(|p| shown_plan(&p));
            let alt = it.next().map(|p| shown_plan(&p));
            match primary {
                Some(p) => (Ok(p), alt),
                None => (
                    Err(cs_lang::mt!(
                        cli_install::NO_METHOD,
                        name = vendor.name(),
                        docs = vendor.docs()
                    )),
                    None,
                ),
            }
        }
        Err(e) => (Err(e.message), None),
    };
    Ok(CliCheck::Install(Box::new(CliInstall {
        name: vendor.name().into(),
        stale,
        plan,
        alt_plan,
        manual: manual(vendor),
    })))
}

/// Runs the plan the user confirmed (or `method` when the user picked an
/// alternative such as Homebrew on macOS), adds the installed binary's folder
/// to the user's `PATH` if the vendor installer did not, then checks the
/// program.
pub async fn run<'a>(
    app: &AppHandle,
    choice: &BrainChoice,
    method: Option<&str>,
    on_line: &'a (dyn Fn(&str) + Send + Sync + 'a),
    stop: &CancellationToken,
) -> ApiResult<String> {
    let lang = lang(app).await;
    let home = home()?;
    let vendor = Vendor::for_choice(&choice.provider)
        .ok_or_else(|| ApiError::invalid(cs_lang::mt!(cli_install::app::NOT_A_CLI)))?;
    let (plans, dirs) = find_plans(app, choice, vendor).await?;
    let plan = match method {
        None => plans.into_iter().next().ok_or_else(|| {
            ApiError::failed(cs_lang::mt!(
                cli_install::NO_METHOD,
                name = vendor.name(),
                docs = vendor.docs()
            ))
        })?,
        Some(wanted) => plans
            .into_iter()
            .find(|p| p.method.name() == wanted)
            .ok_or_else(|| {
                ApiError::failed(cs_lang::mt!(
                    cli_install::CANNOT_INSTALL,
                    name = vendor.name(),
                    skipped = wanted,
                    docs = vendor.docs()
                ))
            })?,
    };
    let path = install::run(&plan, &home, &dirs, on_line, stop)
        .await
        .map_err(|e| {
            log::info!("cli install: {} failed: {e:?}", plan.vendor.program());
            ApiError::failed(e.message(lang))
        })?;
    let name = plan.vendor.name();
    let mut version = None;
    if let Some(kind) = kind_of(&choice.provider)
        && let Some(st) = app.state::<CliBrains>().status(kind, None, true).await
    {
        if st.problem.as_deref() == Some("cli-too-old") || st.path.is_none() {
            return Err(ApiError::failed(st.message.unwrap_or_else(|| {
                cs_lang::mt!(cli_install::app::UNUSABLE, name = name)
            })));
        }
        version = st.version;
    }
    log::info!(
        "cli install: {} installed by {} at {} (version {})",
        plan.vendor.program(),
        plan.method.name(),
        path.display(),
        version.as_deref().unwrap_or("?")
    );
    let shown = path.display().to_string();
    let version = version.map(|v| format!(" {v}")).unwrap_or_default();
    // Check the real persistent PATH (Windows Registry / Unix login shell,
    // without fallback folders) first: many vendor installers (such as Codex)
    // already add their bin folder themselves. Only update user PATH when
    // absent.
    let mut persistent = install::persistent_path(&home).await;
    if !install::on_path(&path, &persistent)
        && plan.vendor.ensure_path()
        && let Some(dir) = path.parent()
    {
        match cs_agent::cli::platform::ensure_dir_on_user_path(dir, &home) {
            Ok(true) => {
                log::info!("cli install: added {} to user PATH", dir.display());
                persistent = install::persistent_path(&home).await;
            }
            Ok(false) => {}
            Err(e) => {
                log::warn!(
                    "cli install: could not add {} to user PATH: {e}",
                    dir.display()
                );
            }
        }
    }
    let mut note = if install::on_path(&path, &persistent) {
        cs_lang::tr!(
            lang,
            cli_install::INSTALLED,
            name = name,
            version = version,
            path = shown
        )
    } else {
        cs_lang::tr!(
            lang,
            cli_install::INSTALLED_OFF_PATH,
            name = name,
            version = version,
            path = shown
        )
    };
    // An older copy that a terminal finds first: the app uses the new one,
    // the user's terminal would not.
    let same = |a: &Path, b: &Path| {
        std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(a, b)| a == b)
    };
    if let Some(first) = install::first_on_path(plan.vendor.program(), &persistent)
        && !same(&first, &path)
    {
        let first_shown = first.display();
        note.push(' ');
        note.push_str(&match install::uninstall_hint(plan.vendor, &first) {
            Some(cmd) => cs_lang::tr!(
                lang,
                cli_install::OLD_COPY_REMOVE,
                old = first_shown,
                command = cmd
            ),
            None => cs_lang::tr!(lang, cli_install::OLD_COPY, old = first_shown),
        });
    }
    Ok(note)
}

/// The vendor's sign-in methods as the stage lists them: the table's, in
/// its order, a terminal method with the command the user would type.
fn shown_methods(vendor: Vendor, lang: cs_lang::Lang) -> Vec<CliSignInMethod> {
    signin::methods(vendor)
        .into_iter()
        .map(|m| CliSignInMethod {
            id: m.id.into(),
            label: (m.label)(lang),
            way: match m.way {
                signin::Way::Here(_) => CliSignInWay::Here,
                signin::Way::Settings => CliSignInWay::Settings,
                signin::Way::Terminal(args) => CliSignInWay::Terminal(
                    std::iter::once(vendor.program())
                        .chain(args.iter().copied())
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            },
        })
        .collect()
}

/// A terminal on the CLI's own sign-in (the app never sees credentials):
/// the command of `method` when it is one the user runs in a terminal,
/// else the program's sign-in command.
pub async fn open_sign_in(
    app: &AppHandle,
    choice: &BrainChoice,
    method: Option<&str>,
) -> ApiResult<()> {
    let (kind, program) = program_of(app, choice).await?;
    let vendor = Vendor::for_choice(&choice.provider);
    let args: Vec<&str> = match method.and_then(|id| signin::method(vendor?, id)) {
        Some(signin::Method {
            way: signin::Way::Terminal(args),
            ..
        }) => args.to_vec(),
        // No method named: a brain's sign-in command, else the bare
        // program (its own first screen).
        _ => kind
            .map(|k| k.login_command().split(' ').skip(1).collect())
            .unwrap_or_default(),
    };
    install::open_terminal(&program, &args).map_err(|e| ApiError::failed(e.to_string()))
}

/// The sign-in the app runs now, one at a time. Dropped (replaced, stopped,
/// the app ending), its process is killed.
#[derive(Default)]
pub struct SignIns(
    std::sync::Mutex<Option<RunningSignIn>>,
    /// The program's own sign-in screen, mirrored on the stage.
    std::sync::Mutex<Option<RunningScreen>>,
    /// The grid the sign-in step last said it shows (columns, rows): the
    /// next program starts at it, so that lines it writes once are
    /// wrapped at the width shown. Two numbers, memory only.
    std::sync::Mutex<Option<(u16, u16)>>,
);

/// A vendor program's own sign-in screen running in a pseudo-terminal.
struct RunningScreen {
    provider: String,
    vendor: Vendor,
    mirror: std::sync::Arc<cs_agent::cli::mirror::Mirror>,
}

struct RunningSignIn {
    provider: String,
    session: signin::SignIn,
    /// Its link went to the browser (once), or the program opens it.
    opened: bool,
}

impl SignIns {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<RunningSignIn>> {
        // Plain data: a panic elsewhere leaves it usable.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The mirrored screen of `choice`'s program, if it runs.
    fn screen(
        &self,
        choice: &BrainChoice,
    ) -> Option<(Vendor, std::sync::Arc<cs_agent::cli::mirror::Mirror>)> {
        self.1
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|r| r.provider == choice.provider)
            .map(|r| (r.vendor, r.mirror.clone()))
    }
}

/// How long a sign-in the app started may stay open.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Starts the vendor's own sign-in command for `method`, hidden, with the
/// same rebuilt environment as a turn (no key of the app's, no token).
/// Only a method the table marks as run by the app; the command and its
/// arguments are the table's, never the caller's.
pub async fn sign_in_start(app: &AppHandle, choice: &BrainChoice, method: &str) -> ApiResult<()> {
    let user_lang = lang(app).await;
    let vendor = Vendor::for_choice(&choice.provider)
        .ok_or_else(|| ApiError::invalid(cs_lang::mt!(cli_install::app::NOT_A_CLI)))?;
    let Some(signin::Method {
        way: signin::Way::Here(spec),
        ..
    }) = signin::method(vendor, method)
    else {
        return Err(ApiError::invalid(cs_lang::tr!(
            user_lang,
            choose_brain::CHOOSE_AN_ACTION_SHOWN
        )));
    };
    let (kind, program) = program_of(app, choice).await?;
    let home = home()?;
    let get = |k: &str| std::env::var_os(k);
    let env = match kind {
        Some(kind) => cs_agent::cli::command::environment(kind, &program, &home, &get, None),
        None => cs_agent::cli::command::plain_environment(&program, &home, &get),
    };
    let spawn = cs_agent::cli::process::Spawn {
        program,
        args: spec.args.iter().map(Into::into).collect(),
        env,
        cwd: home,
        stdin: None,
    };
    let registry = app.state::<CliBrains>().registry();
    log::info!("cli sign-in: starting {} ({method})", vendor.name());
    let session = signin::SignIn::start(spawn, spec, Some(registry), SIGN_IN_TIMEOUT);
    *app.state::<SignIns>().lock() = Some(RunningSignIn {
        provider: choice.provider.clone(),
        session,
        opened: spec.opens_browser,
    });
    Ok(())
}

/// What the running sign-in of `choice` shows. Its link goes to the system
/// browser the first time it is seen (the user's click started this
/// sign-in; the link passed the vendor's list in `signin`), unless the
/// program opens it itself.
pub fn sign_in_view(app: &AppHandle, choice: &BrainChoice) -> Option<CliSignInView> {
    let state = app.state::<SignIns>();
    let mut g = state.lock();
    let run = g.as_mut().filter(|r| r.provider == choice.provider)?;
    let v = run.session.view();
    if !run.opened
        && let Some(link) = v.link.as_deref()
        && let Some(url) = signin::allowed_link(link, run.session.spec().hosts)
    {
        run.opened = true;
        // The host only: the query holds the sign-in's state.
        match crate::page::open_in_browser(&url) {
            Ok(()) => log::info!(
                "cli sign-in: opened the sign-in page on {}",
                url.host_str().unwrap_or_default()
            ),
            Err(e) => log::warn!("cli sign-in: the browser did not open: {}", e.message),
        }
    }
    Some(CliSignInView {
        running: v.running,
        link: v.link,
        refused_link: v.refused_link,
        code: v.code,
        wants_code: v.wants_code,
    })
}

/// Hands the code the vendor's page gave the user to the running sign-in.
/// Not logged, not kept.
pub async fn sign_in_code(app: &AppHandle, choice: &BrainChoice, code: &str) -> ApiResult<()> {
    let user_lang = lang(app).await;
    let state = app.state::<SignIns>();
    let g = state.lock();
    let sent = match g.as_ref().filter(|r| r.provider == choice.provider) {
        Some(run) => run.session.send_code(code),
        None => Err(signin::SignInError::NotRunning),
    };
    sent.map_err(|e| {
        ApiError::unavailable(match e {
            signin::SignInError::NotRunning => {
                cs_lang::tr!(user_lang, choose_brain::SIGN_IN_STOPPED)
            }
            signin::SignInError::NoCodeExpected | signin::SignInError::InvalidCode => {
                cs_lang::tr!(user_lang, choose_brain::ANSWER_THE_STEP_SHOWN)
            }
        })
    })
}

/// Stops the running sign-in and the mirrored sign-in screen, if any
/// (dropped, their programs are killed).
pub fn sign_in_stop(app: &AppHandle) {
    if let Some(state) = app.try_state::<SignIns>() {
        *state.lock() = None;
        *state.1.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Starts the vendor program's own sign-in screen in a pseudo-terminal,
/// with the same rebuilt environment as a turn (no key of the app's, no
/// token), in an empty folder of the app's. The invocation is the vendor
/// table's (`signin::terminal`), never the caller's.
pub async fn terminal_start(app: &AppHandle, choice: &BrainChoice) -> ApiResult<()> {
    let user_lang = lang(app).await;
    let vendor = Vendor::for_choice(&choice.provider)
        .ok_or_else(|| ApiError::invalid(cs_lang::mt!(cli_install::app::NOT_A_CLI)))?;
    let cannot = || {
        ApiError::unavailable(cs_lang::tr!(
            user_lang,
            choose_brain::SIGN_IN_TERMINAL_FALLBACK,
            name = vendor.name()
        ))
    };
    let spec = signin::terminal(vendor).ok_or_else(cannot)?;
    let (kind, program) = program_of(app, choice).await?;
    let home = home()?;
    let get = |k: &str| std::env::var_os(k);
    let env = match kind {
        Some(kind) => cs_agent::cli::command::environment(kind, &program, &home, &get, None),
        None => cs_agent::cli::command::plain_environment(&program, &home, &get),
    };
    let brains = app.state::<CliBrains>();
    let cwd = brains.sign_in_dir();
    tokio::fs::create_dir_all(&cwd).await.map_err(|e| {
        log::warn!(
            "cli sign-in: no folder for the sign-in screen ({})",
            e.kind()
        );
        cannot()
    })?;
    let spawn = cs_agent::cli::process::Spawn {
        program,
        args: spec.args.iter().map(Into::into).collect(),
        env,
        cwd,
        stdin: None,
    };
    // One at a time: the previous one is stopped first.
    sign_in_stop(app);
    let registry = brains.registry();
    log::info!(
        "cli sign-in: starting the sign-in screen of {}",
        vendor.name()
    );
    let size = *app
        .state::<SignIns>()
        .2
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mirror = cs_agent::cli::mirror::Mirror::start(&spawn, spec, size, Some(&registry))
        .await
        .map_err(|e| {
            use cs_agent::cli::pty::PtyError as E;
            // The kind only: the message may hold a path.
            let kind = match e {
                E::Open(_) => "no-pty",
                E::Start { .. } => "not-started",
                _ => "error",
            };
            log::warn!(
                "cli sign-in: the sign-in screen of {} did not start ({kind})",
                vendor.name()
            );
            cannot()
        })?;
    let mirror = std::sync::Arc::new(mirror);
    // A vendor that declares the shape of its sign-in code: a text of that
    // shape copied while this screen shows the sign-in address is pasted
    // on it. The watch holds no reference to the mirror between two looks
    // and ends with it (`sign_in_stop` drops it), so nothing is looked at
    // outside the step.
    if let Some(pattern) = mirror.code_pattern() {
        tauri::async_runtime::spawn(cs_agent::cli::code_watch::watch(
            std::sync::Arc::downgrade(&mirror),
            pattern,
            std::sync::Arc::new(crate::clipboard::SystemClipboard),
            cs_agent::cli::code_watch::PERIOD,
        ));
    }
    *app.state::<SignIns>()
        .1
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(RunningScreen {
        provider: choice.provider.clone(),
        vendor,
        mirror,
    });
    Ok(())
}

/// The longest wait for a change of the mirrored screen, whatever the
/// caller asks.
const SCREEN_WAIT: Duration = Duration::from_secs(10);

/// What the mirrored screen of `choice` shows, after waiting for a change
/// past revision `seen` when given. A link on the vendor's list goes to the
/// system browser the first time one is on the screen (the user's click
/// started this sign-in), unless the table says the program opens it
/// itself. Nothing of the screen is logged.
pub async fn terminal_view(
    app: &AppHandle,
    choice: &BrainChoice,
    seen: Option<u64>,
    wait: Duration,
) -> Option<CliTerminalView> {
    let (_, mirror) = app.state::<SignIns>().screen(choice)?;
    let v = match seen {
        Some(seen) => mirror.changed(seen, wait.min(SCREEN_WAIT)).await,
        None => mirror.view(),
    };
    if let Some(url) = mirror.link_to_open() {
        open_sign_in_page(&url);
    }
    Some(CliTerminalView {
        lines: v.lines,
        styles: v
            .styles
            .iter()
            .map(|row| row.iter().map(shown_run).collect())
            .collect(),
        history: v.history,
        history_styles: v
            .history_styles
            .iter()
            .map(|row| row.iter().map(shown_run).collect())
            .collect(),
        cursor: v.cursor,
        options: v
            .options
            .into_iter()
            .map(|o| CliTerminalOption {
                number: o.number,
                label: o.label,
                selected: o.selected,
            })
            .collect(),
        link: v.link.is_some(),
        link_cells: v.link_cells,
        refused_link: v.refused_link,
        running: v.running,
        revision: v.revision,
    })
}

/// A run of the mirrored screen as the stage takes it: the same lengths,
/// colours and attributes, as data.
fn shown_run(run: &cs_agent::cli::screen::StyleRun) -> CliTerminalRun {
    use cs_agent::cli::screen::Color;
    let colour = |c: Color| match c {
        Color::Default => None,
        Color::Ansi(n) => Some(CliTerminalColor::Ansi(n)),
        Color::Rgb(r, g, b) => Some(CliTerminalColor::Rgb(r, g, b)),
    };
    let s = run.style;
    CliTerminalRun {
        len: run.len,
        fg: colour(s.fg),
        bg: colour(s.bg),
        bold: s.bold,
        dim: s.dim,
        italic: s.italic,
        underline: s.underline,
        inverse: s.inverse,
    }
}

/// Opens a sign-in link that passed the vendor's list. The log gets its
/// host only: the query holds the sign-in's state.
fn open_sign_in_page(url: &tauri::Url) -> bool {
    match crate::page::open_in_browser(url) {
        Ok(()) => {
            log::info!(
                "cli sign-in: opened the sign-in page on {}",
                url.host_str().unwrap_or_default()
            );
            true
        }
        Err(e) => {
            log::warn!("cli sign-in: the browser did not open: {}", e.message);
            false
        }
    }
}

/// The user's press or typing on the mirrored screen's step, for the
/// program. Not logged, not kept.
pub async fn terminal_send(
    app: &AppHandle,
    choice: &BrainChoice,
    input: CliTerminalInput,
) -> ApiResult<()> {
    use cs_agent::cli::mirror::{MirrorError, MirrorInput};
    use cs_agent::cli::pty::Key;
    let user_lang = lang(app).await;
    let stopped = || ApiError::unavailable(cs_lang::tr!(user_lang, choose_brain::SIGN_IN_STOPPED));
    // The hop a key can be followed by in a debug log: its kind, never
    // its content.
    let kind = match &input {
        CliTerminalInput::Key(_) => "key",
        CliTerminalInput::Ctrl(_) => "ctrl",
        CliTerminalInput::Typed(_) => "text",
        CliTerminalInput::Paste(_) => "paste",
        CliTerminalInput::Resize { .. } => "size",
        CliTerminalInput::OpenLink => "link",
        CliTerminalInput::Close => "close",
    };
    let Some((vendor, mirror)) = app.state::<SignIns>().screen(choice) else {
        log::debug!("sign-in terminal: input ({kind}) with no program running");
        return Err(stopped());
    };
    let sent = match input {
        // The window's close control: the program ends with its screen.
        CliTerminalInput::Close => {
            sign_in_stop(app);
            return Ok(());
        }
        CliTerminalInput::Key(name) => {
            let key = match name.as_str() {
                "Enter" => Key::Enter,
                "Backspace" => Key::Backspace,
                "Delete" => Key::Delete,
                "Tab" => Key::Tab,
                "BackTab" => Key::BackTab,
                "Escape" => Key::Escape,
                "Up" => Key::Up,
                "Down" => Key::Down,
                "Left" => Key::Left,
                "Right" => Key::Right,
                "Home" => Key::Home,
                "End" => Key::End,
                "PageUp" => Key::PageUp,
                "PageDown" => Key::PageDown,
                // An arrow with modifiers held, or not a key of the
                // stage's list: nothing is sent.
                other => match cs_server::stage::scene::terminal_modified_arrow(other) {
                    Some((arrow, (shift, alt, ctrl))) => Key::Modified {
                        arrow: match arrow {
                            "Up" => cs_agent::cli::pty::Arrow::Up,
                            "Down" => cs_agent::cli::pty::Arrow::Down,
                            "Left" => cs_agent::cli::pty::Arrow::Left,
                            _ => cs_agent::cli::pty::Arrow::Right,
                        },
                        shift,
                        alt,
                        ctrl,
                    },
                    None => return Ok(()),
                },
            };
            mirror.input(MirrorInput::Key(key)).await
        }
        CliTerminalInput::Ctrl(c) => mirror.input(MirrorInput::Key(Key::Ctrl(c))).await,
        CliTerminalInput::Typed(text) => mirror.input(MirrorInput::Text(text)).await,
        CliTerminalInput::Paste(text) => mirror.input(MirrorInput::Paste(text)).await,
        CliTerminalInput::Resize { cols, rows } => {
            *app.state::<SignIns>()
                .2
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some((cols, rows));
            mirror.resize(cols, rows)
        }
        // The link the screen shows now, checked against the vendor's
        // list again: no address comes from the caller.
        CliTerminalInput::OpenLink => {
            return match mirror.link() {
                Some(url) if open_sign_in_page(&url) => Ok(()),
                _ => Err(ApiError::unavailable(cs_lang::tr!(
                    user_lang,
                    choose_brain::SIGN_IN_TERMINAL_LINK_NOT_OPENED,
                    name = vendor.name()
                ))),
            };
        }
    };
    log::debug!(
        "sign-in terminal: input ({kind}) {}",
        if sent.is_ok() {
            "written to the program"
        } else {
            "not written"
        }
    );
    sent.map_err(|e| match e {
        MirrorError::NotRunning | MirrorError::Write => stopped(),
        MirrorError::InvalidText => ApiError::invalid(cs_lang::tr!(
            user_lang,
            choose_brain::CHOOSE_AN_ACTION_SHOWN
        )),
    })
}

/// Whether the program of `choice` is signed in, for a vendor that is not
/// a brain and whose table has a command that says so without a prompt
/// (`None` otherwise, or when the program is not found or does not
/// answer in time).
pub async fn signed_in(app: &AppHandle, choice: &BrainChoice) -> Option<signin::SignedIn> {
    let state = signed_in_quiet(app, choice).await?;
    // The state only: the output names the account's quota.
    log::info!(
        "cli sign-in: {} signed in: {state:?}",
        Vendor::for_choice(&choice.provider)?.name()
    );
    Some(state)
}

/// [`signed_in`] without its log line, for the poll that runs while the
/// program's sign-in screen is shown. The command is the vendor's
/// declared status command and nothing else: it prompts for nothing and
/// opens nothing, in the user's home, 20 s at most.
pub async fn signed_in_quiet(app: &AppHandle, choice: &BrainChoice) -> Option<signin::SignedIn> {
    let vendor = Vendor::for_choice(&choice.provider)?;
    let check = signin::StatusCheck::of(vendor)?;
    let (_, program) = program_of(app, choice).await.ok()?;
    let home = home().ok()?;
    let spawn = cs_agent::cli::process::Spawn {
        env: cs_agent::cli::command::plain_environment(&program, &home, &|k| std::env::var_os(k)),
        program,
        args: check.args.iter().map(Into::into).collect(),
        cwd: home,
        stdin: None,
    };
    let (exit, stdout, stderr) =
        cs_agent::cli::process::output(&spawn, Duration::from_secs(20), 64 * 1024)
            .await
            .ok()?;
    Some(check.read(exit, &stdout, &stderr))
}

/// The program of `choice` as found on this computer, with its brain kind
/// when it is one: the copy discovery chose for a brain, the vendor's
/// first copy otherwise.
async fn program_of(
    app: &AppHandle,
    choice: &BrainChoice,
) -> ApiResult<(Option<cs_agent::cli::CliKind>, PathBuf)> {
    let vendor = Vendor::for_choice(&choice.provider)
        .ok_or_else(|| ApiError::invalid(cs_lang::mt!(cli_install::app::NOT_A_CLI)))?;
    let Some(kind) = vendor.kind() else {
        let program = vendor.locate(&home()?, None).await.ok_or_else(|| {
            ApiError::unavailable(cs_lang::mt!(
                cli_install::app::NOT_FOUND,
                name = vendor.name()
            ))
        })?;
        return Ok((None, program));
    };
    let provider = kind.provider();
    let path = configured(app, &choice.provider).await;
    // The copy discovery chose (the usable one), not merely the first found.
    let st = app
        .state::<CliBrains>()
        .status(provider, path.as_deref(), false)
        .await;
    let program = match st.and_then(|s| s.path.filter(|_| s.installed)) {
        Some(p) => PathBuf::from(p),
        None => discover::locate(kind, path.as_deref(), &home()?)
            .await
            .ok_or_else(|| {
                ApiError::unavailable(cs_lang::mt!(
                    cli_install::app::NOT_FOUND,
                    name = kind.name()
                ))
            })?,
    };
    Ok((Some(kind), program))
}

/// A terminal on the user's shell, for the commands they run themselves.
pub fn open_terminal() -> ApiResult<()> {
    install::open_shell().map_err(|e| ApiError::failed(e.to_string()))
}

/// The vendor's install page, from the app's own table.
pub fn open_install_page(choice: &BrainChoice) -> ApiResult<()> {
    let vendor = Vendor::for_choice(&choice.provider)
        .ok_or_else(|| ApiError::invalid(cs_lang::mt!(cli_install::app::NOT_A_CLI)))?;
    let url = tauri::Url::parse(vendor.docs()).map_err(|e| ApiError::failed(e.to_string()))?;
    crate::page::open_in_browser(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manual commands the stage shows are the table's for this
    /// computer's OS only, with the vendor's sign-in command.
    #[test]
    fn manual_commands_are_the_install_table() {
        for v in Vendor::ALL {
            let m = manual(v);
            let want: Vec<_> = v
                .manual_all(Os::current())
                .into_iter()
                .filter(|(os, _)| *os == Os::current())
                .collect();
            assert_eq!(m.systems.len(), want.len(), "{v:?}");
            for (sys, (os, cmds)) in m.systems.iter().zip(want) {
                assert_eq!(sys.os, os.name());
                assert_eq!(sys.this_computer, os == Os::current());
                assert_eq!(
                    sys.commands,
                    cmds.into_iter()
                        .map(|c| (c.method.to_string(), c.line))
                        .collect::<Vec<_>>()
                );
            }
            // This computer's first, when the vendor has a method for it
            // (some have none for Windows).
            if m.systems.iter().any(|s| s.this_computer) {
                assert!(m.systems[0].this_computer, "{v:?}");
            }
            assert_eq!(m.docs, v.docs());
            assert_eq!(m.sign_in.as_deref(), v.sign_in_command());
        }
        if Os::current() == Os::MacOs {
            let codex = manual(Vendor::Codex);
            assert_eq!(
                codex.systems[0].commands,
                [
                    (
                        "official install script".to_string(),
                        "curl -fsSL https://chatgpt.com/codex/install.sh | sh".to_string()
                    ),
                    ("Homebrew".into(), "brew install --cask codex".into()),
                    ("npm".into(), "npm install -g @openai/codex".into()),
                ]
            );
            assert_eq!(codex.sign_in.as_deref(), Some("codex login"));
        }
    }

    /// An npm copy that does not run: its package's version, old against
    /// the minimum, broken, with its removal line.
    #[cfg(unix)]
    #[test]
    fn a_broken_old_npm_copy_is_described() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("v20/lib/node_modules/@openai/codex");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@openai/codex","version":"0.115.0"}"#,
        )
        .unwrap();
        std::fs::write(pkg.join("bin/codex.js"), "").unwrap();
        let bin = dir.path().join("v20/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(pkg.join("bin/codex.js"), bin.join("codex")).unwrap();
        let s = stale(Vendor::Codex, &bin.join("codex"), None, false, false);
        assert_eq!(s.version.as_deref(), Some("0.115.0"));
        assert_eq!(s.minimum.as_deref(), Some("0.163.0"));
        assert!(s.broken);
        assert!(
            s.uninstall
                .unwrap()
                .ends_with("npm uninstall -g @openai/codex")
        );
    }
}
