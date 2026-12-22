//! Native Windows USB/UF2 path for EA3 and EAair. Each operation is time bounded by the parent process.
use crate::{firmware, transport};
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    process::Command,
    ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::*},
    Storage::FileSystem::*,
    System::{Ioctl::*, IO::DeviceIoControl},
};

pub fn call(args: &[&str], data: &[u8], timeout: u64) -> Result<String> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("__native_usb").args(args);
    transport::bounded(cmd, data.to_vec(), timeout).with_context(|| format!("USB {}", args[0]))
}

fn target_info(target: &str) -> Result<(&'static str, &'static [&'static str], bool)> {
    match target {
        "00030101" | "01010101" => Ok(("0121", &["nRF52840-nicenano"], false)),
        "00030201" | "01010201" => Ok(("0122", &["nRF52840-nicenano"], false)),
        "00030302" => Ok(("0101", &["ESP32S3-DevKitC-v1.0"], false)),
        "01010301" => Ok(("0101", &["nRF52840-nicenano", "nRF52840-pca10059-v1"], true)),
        _ => bail!("unsupported target"),
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn strings(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}
fn check(rc: u32) -> Result<()> {
    ensure!(rc == CR_SUCCESS, "Configuration Manager: {rc:#x}");
    Ok(())
}
/// Keyboard and EAU1 HID interfaces share one physical device container.
fn devices(bus: &str) -> Result<Vec<String>> {
    let bus = wide(bus);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut n = 0;
    unsafe {
        check(CM_Get_Device_ID_List_SizeW(&mut n, bus.as_ptr(), flags))?;
        let mut buf = vec![0; n as usize];
        check(CM_Get_Device_ID_ListW(
            bus.as_ptr(),
            buf.as_mut_ptr(),
            n,
            flags,
        ))?;
        Ok(strings(&buf))
    }
}
fn usb_parent(id: &str) -> Result<(String, String)> {
    let mut node = 0;
    unsafe {
        check(CM_Locate_DevNodeW(&mut node, wide(id).as_ptr(), 0))?;
        for _ in 0..12 {
            let mut buf = [0u16; 2048];
            check(CM_Get_Device_IDW(
                node,
                buf.as_mut_ptr(),
                buf.len() as u32,
                0,
            ))?;
            let name = strings(&buf)
                .pop()
                .context("missing instance")?
                .to_ascii_uppercase();
            if name.starts_with("USB\\VID_") && name.as_bytes().get(21) == Some(&b'\\') {
                buf.fill(0);
                let mut size = std::mem::size_of_val(&buf) as u32;
                let mut kind = 0;
                check(CM_Get_DevNode_PropertyW(
                    node,
                    &DEVPKEY_Device_LocationPaths,
                    &mut kind,
                    buf.as_mut_ptr().cast(),
                    &mut size,
                    0,
                ))?;
                ensure!(kind == DEVPROP_TYPE_STRING_LIST, "bad location property");
                let mut paths = strings(&buf).into_iter().filter(|s| {
                    s.starts_with("PCIROOT(")
                        && s.contains("#USBROOT(")
                        && s.rsplit_once("#USB(").is_some_and(|(_, v)| {
                            v.strip_suffix(')')
                                .is_some_and(|p| p.parse::<u32>().is_ok())
                        })
                });
                let path = paths.next().context("no physical USB path")?;
                ensure!(paths.next().is_none(), "ambiguous USB path");
                return Ok((name, path));
            }
            check(CM_Get_Parent(&mut node, node, 0))?;
        }
    }
    bail!("USB parent missing")
}
fn physical(id: &str) -> Result<String> {
    Ok(usb_parent(id)?.1)
}
fn uid_matches(name: &str, uid: &str) -> bool {
    name.ends_with(&format!("\\{}", uid.to_ascii_uppercase()))
}
fn physical_checked(id: &str, uid: Option<&str>) -> Result<String> {
    let (name, path) = usb_parent(id)?;
    if let Some(uid) = uid {
        ensure!(uid_matches(&name, uid), "bootloader UID mismatch");
    }
    Ok(path)
}
fn location(pid: &str, uid: &str) -> Result<String> {
    ensure!(uid.len() == 16 && hex::decode(uid).is_ok(), "invalid UID");
    let ids: Vec<_> = devices("USB")?
        .into_iter()
        .filter(|id| {
            ["0121", "0122", "0101"]
                .iter()
                .any(|p| id.eq_ignore_ascii_case(&format!("USB\\VID_1D50&PID_{p}\\{uid}")))
        })
        .collect();
    ensure!(
        ids.len() == 1 && ids[0].eq_ignore_ascii_case(&format!("USB\\VID_1D50&PID_{pid}\\{uid}")),
        "missing, duplicate or moved identity"
    );
    physical(&ids[0])
}
fn number(path: &str) -> Result<(u32, u32)> {
    let f = OpenOptions::new().access_mode(0).share_mode(7).open(path)?;
    let mut out = STORAGE_DEVICE_NUMBER::default();
    let mut len = 0;
    let size = std::mem::size_of_val(&out) as u32;
    let ok = unsafe {
        DeviceIoControl(
            f.as_raw_handle(),
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            ptr::null(),
            0,
            (&mut out as *mut STORAGE_DEVICE_NUMBER).cast(),
            size,
            &mut len,
            ptr::null_mut(),
        )
    };
    ensure!(
        ok != 0 && len == size && out.DeviceNumber != u32::MAX,
        "disk identity unavailable"
    );
    Ok((out.DeviceType, out.DeviceNumber))
}
fn disk(id: &str) -> Result<Option<String>> {
    let id = wide(id);
    let mut n = 0;
    unsafe {
        check(CM_Get_Device_Interface_List_SizeW(
            &mut n,
            &GUID_DEVINTERFACE_DISK,
            id.as_ptr(),
            0,
        ))?;
        let mut buf = vec![0; n as usize];
        check(CM_Get_Device_Interface_ListW(
            &GUID_DEVINTERFACE_DISK,
            id.as_ptr(),
            buf.as_mut_ptr(),
            n,
            0,
        ))?;
        let mut paths = strings(&buf);
        ensure!(paths.len() <= 1, "ambiguous disk");
        Ok(paths.pop())
    }
}
fn volume(path: &str, target: &str, uid: &str) -> Result<Option<String>> {
    let (_, boards, check_uid) = target_info(target)?;
    ensure!(uid.len() == 16 && hex::decode(uid).is_ok(), "invalid UID");
    let mut found = None;
    for id in devices("USBSTOR")? {
        let Some(dev) = disk(&id)? else { continue };
        if physical_checked(&id, check_uid.then_some(uid))? != path {
            continue;
        }
        let disk_number = number(&dev)?;
        let drives = unsafe { GetLogicalDrives() };
        for i in 0..26 {
            if drives & (1 << i) == 0 {
                continue;
            }
            let drive = format!("{}:", (b'A' + i) as char);
            let root = format!("{drive}\\");
            if unsafe { GetDriveTypeW(wide(&root).as_ptr()) } != 2
                || number(&format!(r"\\.\{drive}")).ok() != Some(disk_number)
            {
                continue;
            }
            let mut fsname = [0; 32];
            let mut serial = 0;
            let mut guid = [0; 64];
            if unsafe {
                GetVolumeNameForVolumeMountPointW(wide(&root).as_ptr(), guid.as_mut_ptr(), 64)
            } == 0
            {
                continue;
            }
            let guid = strings(&guid).pop().context("missing volume GUID")?;
            if number(guid.trim_end_matches('\\')).ok() != Some(disk_number) {
                continue;
            }
            if unsafe {
                GetVolumeInformationW(
                    wide(&guid).as_ptr(),
                    ptr::null_mut(),
                    0,
                    &mut serial,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    fsname.as_mut_ptr(),
                    32,
                )
            } == 0
            {
                continue;
            }
            ensure!(
                matches!(
                    strings(&fsname).first().map(String::as_str),
                    Some("FAT" | "FAT12" | "FAT16" | "FAT32")
                ),
                "unexpected filesystem"
            );
            let info = match fs::read_to_string(format!("{guid}INFO_UF2.TXT")) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                other => other?,
            };
            let ids: Vec<_> = info
                .lines()
                .filter_map(|l| l.strip_prefix("Board-ID:"))
                .map(str::trim)
                .collect();
            ensure!(
                ids.len() == 1 && boards.iter().any(|b| *b == ids[0]) && found.is_none(),
                "wrong Board-ID or multiple volumes"
            );
            found = Some(format!("{root}|{}|{serial}|{guid}", disk_number.1));
        }
    }
    Ok(found)
}

fn stable_volume(path: &str, target: &str, uid: &str, expected: Option<&str>) -> Result<String> {
    wait_stable(expected, || volume(path, target, uid))
}

fn wait_stable(
    expected: Option<&str>,
    mut probe: impl FnMut() -> Result<Option<String>>,
) -> Result<String> {
    let start = Instant::now();
    let mut previous = None;
    let mut last_error = None;
    let limit = Duration::from_secs(if expected.is_some() { 5 } else { 24 });
    while start.elapsed() < limit {
        let current = match probe() {
            Ok(v) => v,
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(transport::transient) =>
            {
                last_error = Some(e);
                None
            }
            Err(e) => return Err(e.context("identify UF2 volume")),
        };
        if let Some(ref token) = current {
            ensure!(
                expected.is_none_or(|want| want == token),
                "UF2 volume identity changed"
            );
            if previous.as_ref() == Some(token) {
                return Ok(token.clone());
            }
        }
        previous = current;
        std::thread::sleep(Duration::from_millis(300));
    }
    if let Some(e) = last_error {
        return Err(e.context("UF2 volume did not stabilize"));
    }
    bail!("UF2 volume did not stabilize")
}

fn wait_released(path: &str) -> Result<()> {
    let start = Instant::now();
    let mut absent = false;
    while start.elapsed() < Duration::from_secs(8) {
        let mut present = false;
        for id in devices("USBSTOR")? {
            if disk(&id)?.is_some() && physical(&id)? == path {
                present = true;
                break;
            }
        }
        if !present && absent {
            return Ok(());
        }
        absent = !present;
        std::thread::sleep(Duration::from_millis(300));
    }
    bail!("USB storage still present at previous location")
}

pub fn worker() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(2).collect();
    let [op, target, rest @ ..] = args.as_slice() else {
        bail!("missing request")
    };
    let (pid, _, _) = target_info(target)?;
    match op.as_str() {
        "location" => {
            let [uid] = rest else { bail!("missing uid") };
            println!("{}", location(pid, uid)?);
        }
        "mount" => {
            let [location, uid] = rest else {
                bail!("missing mount request")
            };
            println!("{}", stable_volume(location, target, uid, None)?);
        }
        "released" => {
            let [location] = rest else {
                bail!("missing location")
            };
            wait_released(location)?;
        }
        "write" => {
            let [location, uid, mount] = rest else {
                bail!("missing write request")
            };
            let mut data = Vec::new();
            std::io::stdin().read_to_end(&mut data)?;
            ensure!(
                firmware::parse_uf2(&data)?.target == *target,
                "unexpected image"
            );
            for attempt in 0..3 {
                let token = stable_volume(location, target, uid, Some(mount))?;
                let guid = token.rsplit('|').next().context("missing UF2 volume")?;
                let mut f = match OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .share_mode(0)
                    .open(format!("{guid}EA-UPDATE.UF2"))
                {
                    Ok(file) => file,
                    Err(e) if transport::transient(&e) && attempt < 2 => continue,
                    Err(e) if transport::transient(&e) => {
                        println!("io create {}", e.raw_os_error().unwrap());
                        return Ok(());
                    }
                    Err(e) => return Err(e).context("create EA-UPDATE.UF2"),
                };
                if let Err(e) = f.write_all(&data) {
                    println!("io write {}", e.raw_os_error().unwrap_or(-1));
                } else if let Err(e) = f.sync_all() {
                    println!("io flush {}", e.raw_os_error().unwrap_or(-1));
                }
                break;
            }
        }
        _ => bail!("bad request"),
    }
    Ok(())
}
