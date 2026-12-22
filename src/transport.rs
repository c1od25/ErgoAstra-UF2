use crate::{Device, Identity};
use anyhow::{bail, ensure, Context, Result};
#[cfg(windows)]
use std::io::Read;
use std::{
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

// Every blocking Windows API call lives in a disposable process. A timeout
// is not a confirmed I/O failure and must never trigger another write.
pub(crate) fn bounded(mut cmd: Command, input: Vec<u8>, seconds: u64) -> Result<String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let output = thread::spawn(move || std::io::read_to_string(&mut stdout));
    let errors = thread::spawn(move || std::io::read_to_string(&mut stderr));
    let writer = thread::spawn(move || stdin.write_all(&input));
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some()
            && output.is_finished()
            && errors.is_finished()
            && writer.is_finished()
        {
            break;
        }
        if start.elapsed() >= Duration::from_secs(seconds) {
            let _ = child.kill();
            bail!("operation timed out after {seconds}s; check USB state before continuing")
        }
        thread::sleep(Duration::from_millis(40));
    }
    let status = child.wait()?;
    let error = errors
        .join()
        .map_err(|_| anyhow::anyhow!("stderr thread"))??;
    ensure!(status.success(), "{status}: {}", error.trim());
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("input thread"))??;
    Ok(output
        .join()
        .map_err(|_| anyhow::anyhow!("stdout thread"))??
        .trim()
        .to_string())
}

fn ps(op: &str, vars: &[(&str, &str)], data: Vec<u8>, timeout: u64) -> Result<String> {
    let shell =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").context("missing SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut cmd = Command::new(shell);
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("usb.ps1"),
    ]);
    cmd.env("EA_OP", op);
    for (key, value) in vars {
        cmd.env(key, value);
    }
    bounded(cmd, data, timeout).with_context(|| format!("Windows {op}"))
}

fn hid(device: Option<&Device>) -> Result<Vec<Device>> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("__worker");
    let text = bounded(cmd, serde_json::to_vec(&device)?, 8)?;
    Ok(serde_json::from_str(&text)?)
}

#[cfg(windows)]
pub fn worker() -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let request: Option<Device> = serde_json::from_str(&input)?;
    let api = hidapi::HidApi::new()?;
    let mut found = vec![];
    for info in api.device_list().filter(|d| {
        d.vendor_id() == 0x1d50
            && matches!(d.product_id(), 0x121 | 0x122 | 0x101)
            && d.usage_page() == 0xff31
            && d.usage() == 0x74
    }) {
        let dev = info.open_device(&api)?;
        let mut buf = [0u8; 64];
        buf[0] = 1;
        ensure!(dev.get_feature_report(&mut buf)? == 64, "short HID report");
        let d = decode(&buf, info.product_id())?;
        ensure!(
            info.serial_number()
                .is_some_and(|sn| sn.eq_ignore_ascii_case(&d.uid)),
            "USB serial/UID mismatch"
        );
        found.push((d, dev, buf));
    }
    if let Some(want) = request {
        let mut matches = found.iter_mut().filter(|(d, _, _)| d.uid == want.uid);
        let (d, dev, buf) = matches.next().context("device disconnected")?;
        ensure!(
            matches.next().is_none() && d.target == want.target && d.build == want.build,
            "ambiguous or changed device"
        );
        buf[1] = 0xa5;
        dev.send_feature_report(buf)?;
        let mut ready = [0u8; 64];
        ready[0] = 1;
        buf[1] = 1;
        ensure!(
            dev.get_feature_report(&mut ready)? == 64 && ready == *buf,
            "missing UF2 READY"
        );
    }
    println!(
        "{}",
        serde_json::to_string(&found.into_iter().map(|(d, _, _)| d).collect::<Vec<_>>())?
    );
    Ok(())
}

#[cfg(not(windows))]
pub fn worker() -> Result<()> {
    bail!("Windows only")
}

#[cfg(windows)]
pub(crate) fn decode(buf: &[u8; 64], pid: u16) -> Result<Device> {
    ensure!(
        buf[..2] == [1, 0] && buf[2..10] != [0; 8],
        "bad or busy HID identity"
    );
    let id = Identity::parse(&buf[18..])?;
    ensure!(
        pid == match id.role() {
            "left" => 0x121,
            "right" => 0x122,
            _ => 0x101,
        },
        "PID/role mismatch"
    );
    Ok(Device {
        uid: hex::encode_upper(&buf[2..10]),
        target: id.target,
        version: id.version,
        build: id.build,
        legacy: None,
    })
}

pub fn scan(uid: Option<&str>, legacy: Option<&str>) -> Result<Vec<Device>> {
    if let Some(port) = legacy {
        let uid = uid.context("legacy requires --uid")?.to_uppercase();
        ensure!(
            uid.len() == 16 && hex::decode(&uid).is_ok(),
            "invalid USB serial"
        );
        let raw = ps(
            "identify",
            &[("EA_UID", &uid), ("EA_PORT", port)],
            vec![],
            16,
        )?;
        return Ok(vec![serde_json::from_str(&raw)?]);
    }
    hid(None)
}

pub fn location(d: &Device) -> Result<String> {
    #[cfg(windows)]
    if d.legacy.is_none() {
        return crate::native::call(&["location", &d.target, &d.uid], &[], 12);
    }
    let value = ps(
        "location",
        &[("EA_UID", &d.uid), ("EA_TARGET", &d.target)],
        vec![],
        12,
    )?;
    ensure!(
        value.starts_with("PCIROOT(") && !value.contains('\n'),
        "missing or ambiguous USB path"
    );
    Ok(value)
}

pub fn enter(d: &Device) -> Result<()> {
    if let Some(port) = &d.legacy {
        ps(
            "legacy",
            &[
                ("EA_UID", &d.uid),
                ("EA_PORT", port),
                ("EA_TARGET", &d.target),
            ],
            vec![],
            16,
        )?;
    } else {
        hid(Some(d))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn board(esp: bool) -> &'static str {
    if esp {
        "ESP32S3-DevKitC-v1.0"
    } else {
        "nRF52840-nicenano"
    }
}

#[cfg(windows)]
pub(crate) fn transient(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(2 | 3 | 15 | 21 | 32 | 34 | 55 | 433 | 1167)
    )
}

pub fn released(location: &str, id: &Identity) -> Result<()> {
    #[cfg(windows)]
    {
        crate::native::call(&["released", &id.target, location], &[], 12)?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        ps(
            "released",
            &[("EA_LOCATION", location), ("EA_TARGET", &id.target)],
            vec![],
            15,
        )?;
        Ok(())
    }
}

pub fn boot_volume(location: &str, id: &Identity, uid: &str) -> Result<String> {
    #[cfg(windows)]
    {
        crate::native::call(&["mount", &id.target, location, uid], &[], 32)
    }
    #[cfg(not(windows))]
    {
        ps(
            "mount",
            &[
                ("EA_LOCATION", location),
                ("EA_BOARD", board(id.esp())),
                ("EA_TARGET", &id.target),
                ("EA_UID", uid),
            ],
            vec![],
            32,
        )
    }
}

// Only an explicit worker I/O report can authorize recovery. Child failures
// (identity checks, timeouts, unexpected output) are hard stops.
fn write_report(output: String) -> Result<Option<String>> {
    if output.is_empty() {
        return Ok(None);
    }
    let fields: Vec<_> = output.split_ascii_whitespace().collect();
    ensure!(
        matches!(fields.as_slice(), ["io", "create" | "write" | "flush" | "close", code]
        if code.parse::<i32>().is_ok()),
        "unexpected write response: {output}"
    );
    Ok(Some(output))
}

pub fn write(
    mount: &str,
    location: &str,
    id: &Identity,
    uid: &str,
    data: &[u8],
) -> Result<Option<String>> {
    #[cfg(windows)]
    {
        return write_report(crate::native::call(
            &["write", &id.target, location, uid, mount],
            data,
            45,
        )?);
    }
    #[cfg(not(windows))]
    {
        ps(
            "write",
            &[
                ("EA_LOCATION", location),
                ("EA_BOARD", board(id.esp())),
                ("EA_TARGET", &id.target),
                ("EA_UID", uid),
                ("EA_MOUNT", mount),
            ],
            data.to_vec(),
            45,
        )
        .and_then(write_report)
    }
}

pub fn wait_for(original: &Device, id: &Identity, allow_old: bool) -> Result<Device> {
    let start = Instant::now();
    let mut last_error = None;
    let mut old_seen = false;
    while start.elapsed() < Duration::from_secs(25) {
        thread::sleep(Duration::from_millis(750));
        let devices = match hid(None) {
            Ok(devices) => devices,
            Err(error) => {
                old_seen = false;
                last_error = Some(error);
                continue;
            }
        };
        let mut matching = devices.into_iter().filter(|d| d.uid == original.uid);
        if let Some(d) = matching.next() {
            ensure!(
                matching.next().is_none() && d.target == id.target,
                "unexpected target or duplicate UID"
            );
            if d.build == id.build && d.version == id.version {
                return Ok(d);
            }
            ensure!(
                d.build == original.build && d.version == original.version,
                "unexpected application after write"
            );
            if allow_old && old_seen {
                return Ok(d);
            }
            old_seen = true;
        } else {
            old_seen = false;
        }
    }
    if let Some(e) = last_error {
        return Err(e.context("HID re-enumeration failed"));
    }
    bail!("no matching application/build after reboot")
}
