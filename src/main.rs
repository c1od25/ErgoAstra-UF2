mod firmware;
#[cfg(windows)]
mod native;
mod transport;

use anyhow::{bail, ensure, Context, Result};
use clap::{Args, Parser, Subcommand};
use firmware::{Identity, Image};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(
    version,
    about = "ErgoAstra UF2 updater • scan and verify never reboot devices"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Discover vendor HID targets. Legacy EA3 needs both --legacy-port and --uid.
    Scan {
        #[arg(long, requires = "uid")]
        legacy_port: Option<String>,
        #[arg(long, requires = "legacy_port")]
        uid: Option<String>,
    },
    /// Offline UF2, SHA256 and target checks.
    Verify(Source),
    /// Match every requested application before sending the first reboot.
    Flash {
        #[command(flatten)]
        source: Source,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        uid: Option<String>,
        /// Existing EA3 CDC (half) or UART0 bridge (receiver); never auto-probe COM ports.
        #[arg(long, requires = "uid")]
        legacy_port: Option<String>,
        /// Print the device plan only.
        #[arg(long)]
        dry_run: bool,
    },
    /// Recheck uncertain steps, then continue pending targets. Never repeat a write.
    Resume {
        #[arg(long, default_value = "last")]
        session: PathBuf,
        /// Continue a single EAair receiver still in UF2 before the first write.
        #[arg(long)]
        boot_uid: Option<String>,
    },
}

#[derive(Args, Serialize, Deserialize)]
struct Source {
    #[arg(long, required_unless_present = "file", conflicts_with = "file")]
    package: Option<PathBuf>,
    #[arg(long, required_unless_present = "package")]
    file: Option<PathBuf>,
    #[arg(long, requires = "file")]
    sha256: Option<String>,
}

impl Source {
    fn load(&self) -> Result<Vec<Image>> {
        let path = self
            .package
            .as_ref()
            .or(self.file.as_ref())
            .context("select a file or package")?;
        ensure!(
            path.is_dir() == self.package.is_some(),
            "expected {}: {}",
            if self.package.is_some() {
                "directory"
            } else {
                "file"
            },
            path.display()
        );
        firmware::load(path, self.sha256.as_deref())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Device {
    uid: String,
    target: String,
    build: String,
    version: String,
    #[serde(default)]
    legacy: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
enum Phase {
    Pending,
    RebootRequested,
    Writing,
    Reconnecting,
    Verified,
}

#[derive(Serialize, Deserialize)]
struct Step {
    device: Device,
    sha256: String,
    expected: Identity,
    location: String,
    phase: Phase,
    #[serde(default)]
    retried: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_io_error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Session {
    source: Source,
    steps: Vec<Step>,
}

fn plan(
    images: &[Image],
    devices: &[Device],
    model: Option<&str>,
    role: Option<&str>,
    uid: Option<&str>,
) -> Result<Vec<Step>> {
    ensure!(uid.is_some() || model.is_some(), "specify --uid or --model");
    let mut steps = Vec::new();
    for image in images {
        let id = &image.id;
        if model.is_some_and(|m| !id.model().eq_ignore_ascii_case(m))
            || role.is_some_and(|r| r != id.role())
        {
            continue;
        }
        let mut matches = devices
            .iter()
            .filter(|d| d.target == id.target && uid.is_none_or(|u| d.uid.eq_ignore_ascii_case(u)));
        let Some(device) = matches.next() else {
            if uid.is_some() {
                continue;
            }
            bail!("missing {} {}", id.model(), id.role())
        };
        ensure!(
            matches.next().is_none(),
            "ambiguous {} {}; specify --uid",
            id.model(),
            id.role()
        );
        ensure!(
            !steps.iter().any(|s: &Step| s.device.uid == device.uid),
            "duplicate device UID"
        );
        steps.push(Step {
            device: device.clone(),
            expected: id.clone(),
            sha256: image.sha256.clone(),
            location: String::new(),
            phase: Phase::Pending,
            retried: false,
            last_io_error: None,
        });
    }
    ensure!(
        !steps.is_empty() && (uid.is_none() || steps.len() == 1),
        "no unique compatible device"
    );
    Ok(steps)
}

fn journal() -> Result<PathBuf> {
    let root =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Windows LOCALAPPDATA required")?)
            .join("ErgoAstra/Updater");
    fs::create_dir_all(&root)?;
    Ok(root)
}

fn save(session: &Session, path: &Path) -> Result<()> {
    let temp = path.with_extension("new");
    let mut f = fs::File::create(&temp)?;
    f.write_all(&serde_json::to_vec_pretty(session)?)?;
    f.sync_all()?;
    drop(f);
    fs::rename(temp, path)?;
    Ok(())
}

fn needs_retry(step: &Step, device: &Device, location: &str, io_failed: bool) -> Result<bool> {
    ensure!(
        device.uid == step.device.uid
            && device.target == step.expected.target
            && location == step.location,
        "unexpected identity or USB location"
    );
    if device.build == step.expected.build && device.version == step.expected.version {
        return Ok(false);
    }
    ensure!(
        io_failed
            && !step.retried
            && step.device.legacy.is_none()
            && device.build == step.device.build
            && device.version == step.device.version,
        "unverified write; automatic retry unavailable"
    );
    Ok(true)
}

fn run(mut session: Session, path: &Path, images: &[Image], boot_uid: Option<&str>) -> Result<()> {
    if let Some(uid) = boot_uid {
        ensure!(
            matches!(session.steps.as_slice(), [s] if !s.retried && s.phase == Phase::RebootRequested
                && s.expected.target == "01010301" && s.device.uid == uid),
            "boot recovery requires a matching, unwritten EAair receiver session"
        );
    }
    for s in &session.steps {
        ensure!(
            images
                .iter()
                .any(|i| i.id == s.expected && i.sha256 == s.sha256)
                && s.device.target == s.expected.target,
            "session does not match firmware"
        );
    }
    for i in 0..session.steps.len() {
        let s = &session.steps[i];
        if s.phase == Phase::Verified {
            continue;
        }
        let (uid, id, location) = (s.device.uid.clone(), s.expected.clone(), s.location.clone());
        eprintln!("{uid} {} {} {:?}", id.model(), id.role(), s.phase);
        let device = s.device.clone();
        let mut pending = s.phase == Phase::Pending;
        if pending && i > 0 {
            let prev = &session.steps[i - 1];
            transport::released(&prev.location, &prev.expected)
                .context("previous boot volume still present")?;
        }
        loop {
            if pending {
                ensure!(transport::location(&device)? == location, "device moved");
                eprintln!("{uid}: requesting UF2; waiting for the boot volume");
                session.steps[i].phase = Phase::RebootRequested;
                save(&session, path)?;
                transport::enter(&device)?;
            }
            let mut io_failure = None;
            if pending || boot_uid.is_some() {
                let mount = transport::boot_volume(&location, &id, &uid)?;
                eprintln!(
                    "{uid}: writing {} to {}",
                    id.build,
                    mount.split('|').next().unwrap()
                );
                session.steps[i].phase = Phase::Writing;
                save(&session, path)?;
                let img = images.iter().find(|img| img.id == id).unwrap();
                io_failure = transport::write(&mount, &location, &id, &uid, &img.data)?;
                if let Some(report) = &io_failure {
                    session.steps[i].last_io_error = Some(report.clone());
                    eprintln!("{uid}: UF2 {report}; verifying application before recovery");
                }
                eprintln!("{uid}: waiting for application and build ID");
                session.steps[i].phase = Phase::Reconnecting;
                save(&session, path)?;
            }
            let observed =
                transport::wait_for(&device, &id, io_failure.is_some()).with_context(|| {
                    format!(
                        "unconfirmed result ({}); inspect device before resume",
                        io_failure.as_deref().unwrap_or("reconnect")
                    )
                })?;
            if !needs_retry(
                &session.steps[i],
                &observed,
                &transport::location(&observed)?,
                io_failure.is_some(),
            )? {
                break;
            }
            transport::released(&location, &id)?;
            session.steps[i].retried = true;
            save(&session, path)?;
            eprintln!("{uid}: original application confirmed, retrying UF2 once");
            pending = true;
        }
        session.steps[i].phase = Phase::Verified;
        save(&session, path)?;
        println!("verified {uid} {} {}", id.version, id.build);
    }
    Ok(())
}

fn main() -> Result<()> {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("__native_usb")) {
        return native::worker();
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("__worker")) {
        return transport::worker();
    }
    let cmd = Cli::parse().command;
    if let Action::Verify(source) = cmd {
        for img in source.load()? {
            let id = &img.id;
            println!(
                "OK {} {} {} {} {} {}",
                id.model(),
                id.role(),
                id.target,
                id.version,
                id.build,
                img.sha256
            );
        }
        return Ok(());
    }
    ensure!(cfg!(windows), "device operations require Windows");
    let dir = journal()?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("lock"))?;
    lock.try_lock().context("another updater is active")?;
    match cmd {
        Action::Scan { uid, legacy_port } => {
            let rows=transport::scan(uid.as_deref(),legacy_port.as_deref())?.into_iter().map(|d|{
                let model=if d.target.starts_with("0003"){"EA3"}else{"EAair"};
                let role=match d.target.get(4..6){Some("01")=>"left",Some("02")=>"right",_=>"dongle"};
                serde_json::json!({"model":model,"role":role,"target":d.target,"uid":d.uid,
                    "build":d.build,"version":d.version,"transport":d.legacy.as_deref().unwrap_or("HID")})
            }).collect::<Vec<_>>();
            println!("{}", serde_json::to_string_pretty(&rows)?);
        }
        Action::Flash {
            mut source,
            model,
            role,
            uid,
            legacy_port,
            dry_run,
        } => {
            let absolute = |p: PathBuf| std::path::absolute(p);
            source.package = source.package.map(absolute).transpose()?;
            source.file = source.file.map(absolute).transpose()?;
            let images = source.load()?;
            let devices = transport::scan(uid.as_deref(), legacy_port.as_deref())?;
            let mut steps = plan(
                &images,
                &devices,
                model.as_deref(),
                role.as_deref(),
                uid.as_deref(),
            )?;
            for s in &mut steps {
                s.location = transport::location(&s.device)?;
                println!(
                    "{} {} {} -> {}",
                    s.device.uid, s.expected.target, s.device.build, s.expected.build
                );
            }
            if dry_run {
                return Ok(());
            }
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            let path = dir.join(format!("{stamp}.json"));
            let session = Session { steps, source };
            save(&session, &path)?;
            fs::write(dir.join("last"), stamp.to_string())?;
            eprintln!("Session: {}", path.display());
            run(session, &path, &images, None)?;
        }
        Action::Resume { session, boot_uid } => {
            let path = if session == Path::new("last") {
                let stamp = fs::read_to_string(dir.join("last"))?.parse::<u128>()?;
                dir.join(format!("{stamp}.json"))
            } else {
                session
            };
            let session: Session = serde_json::from_slice(&fs::read(&path)?)?;
            let images = session.source.load()?;
            run(session, &path, &images, boot_uid.as_deref())?;
        }
        Action::Verify(_) => unreachable!(),
    }
    Ok(())
}
