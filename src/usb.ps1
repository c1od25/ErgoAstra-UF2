# Embedded Windows PnP/volume adapter. Inputs are data, never PowerShell source.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$op = $env:EA_OP

function PhysicalPath([string]$id, [switch]$CheckUid) {
    for ($i = 0; $id -and $i -lt 12; $i++) {
        if ($id -match '^USB\\VID_[0-9A-F]{4}&PID_[0-9A-F]{4}\\') {
            if ($CheckUid -and ($env:EA_UID -notmatch '^[A-F0-9]{16}$' -or
                !$id.EndsWith("\"+$env:EA_UID,[StringComparison]::OrdinalIgnoreCase))) {
                throw 'Bootloader UID mismatch'
            }
            $paths = @((Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_LocationPaths).Data |
                Where-Object { $_ -match '^PCIROOT\(.*#USBROOT\(.*#USB\(\d+\)$' })
            if ($paths.Count -eq 1) { return $paths[0] }
            return
        }
        $id = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Parent -ErrorAction SilentlyContinue).Data
    }
}

function FindVolume {
    foreach ($disk in Get-CimInstance Win32_DiskDrive -Filter "InterfaceType='USB'") {
        if ((PhysicalPath $disk.PNPDeviceID) -ne $env:EA_LOCATION) { continue }
        foreach ($part in Get-CimAssociatedInstance -InputObject $disk -Association Win32_DiskDriveToDiskPartition) {
            foreach ($vol in Get-CimAssociatedInstance -InputObject $part -Association Win32_LogicalDiskToPartition) {
                if ($vol.FileSystem -notmatch '^FAT(12|16|32)?$') { continue }
                $root = "$($vol.DeviceID)\"
                $info = Join-Path $root INFO_UF2.TXT
                if (!(Test-Path -LiteralPath $info -PathType Leaf)) { continue }
                $ids = @(Get-Content -LiteralPath $info | Where-Object { $_ -match '^Board-ID:' } |
                    ForEach-Object { ($_ -replace '^Board-ID:\s*','').Trim() })
                if ($ids.Count -ne 1) { throw 'Missing or ambiguous Board-ID' }
                if ($env:EA_TARGET -ceq '01010301') {
                    if ($ids[0] -cnotin @($env:EA_BOARD, 'nRF52840-pca10059-v1')) {
                        throw 'Receiver Board-ID mismatch'
                    }
                    if ((PhysicalPath $disk.PNPDeviceID -CheckUid) -ne $env:EA_LOCATION) {
                        throw 'Receiver moved'
                    }
                } elseif ($ids[0] -cne $env:EA_BOARD) { throw 'Bootloader Board-ID mismatch' }
                if (!$vol.VolumeSerialNumber -or $null -eq $disk.Index) { continue }
                "$root|$($disk.Index)|$($vol.VolumeSerialNumber)|$($disk.PNPDeviceID)"
            }
        }
    }
}

function StableVolume {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $previous = $null
    $limit = if ($op -eq 'mount') { 24 } else { 8 }
    do {
        try { $volumes = @(FindVolume) } catch {
            $cause = $_.Exception.GetBaseException()
            if ($cause -isnot [IO.IOException] -or
                ($cause.HResult -band 0xffff) -notin 2,3,15,21,32,34,55,433,1167) { throw }
            $volumes = @()
        }
        if ($volumes.Count -gt 1) { throw 'Multiple volumes at target' }
        if ($volumes.Count -eq 1) {
            if ($op -eq 'write' -and $env:EA_MOUNT -cne $volumes[0]) { throw 'Volume identity changed' }
            if ($previous -ceq $volumes[0]) { return $previous }
            $previous = $volumes[0]
        } else { $previous = $null }
        Start-Sleep -Milliseconds 300
    } while ($timer.Elapsed.TotalSeconds -lt $limit)
    throw 'UF2 volume did not stabilize'
}

if ($op -in 'mount','write','released') {
    if ($env:EA_LOCATION -notmatch '^PCIROOT\(.*#USBROOT\(.*#USB\(\d+\)$') { throw 'Invalid location' }
    if ($op -eq 'released') {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $absent = $false
        do {
            $present = @(Get-CimInstance Win32_DiskDrive -Filter "InterfaceType='USB'" |
                Where-Object { (PhysicalPath $_.PNPDeviceID) -eq $env:EA_LOCATION })
            if (!$present.Count -and $absent) { return }
            $absent = !$present.Count
            Start-Sleep -Milliseconds 300
        } while ($timer.Elapsed.TotalSeconds -lt 10)
        throw 'USB storage still present at previous location'
    }
    if ($op -eq 'mount') { StableVolume; return }
    if ($op -eq 'write') {
        $data = [IO.MemoryStream]::new()
        [Console]::OpenStandardInput().CopyTo($data)
        if (!$data.Length -or $data.Length % 512) { throw 'Incomplete UF2 transfer' }
    }
    for ($attempt=0; $attempt -lt 3; $attempt++) {
        $token = StableVolume
        $file = Join-Path ($token.Split('|')[0]) 'EA-UPDATE.UF2'
        try {
            $out = [IO.File]::Open($file,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
            break
        } catch {
            $code = $_.Exception.GetBaseException().HResult -band 0xffff
            if ($code -notin 2,3,15,21,32,34,55,433,1167) { throw }
            if ($attempt -eq 2) { "io create $code"; return }
        }
    }
    $stage = 'write'
    $failure = $null
    try {
        $out.Write($data.GetBuffer(),0,$data.Length)
        $stage = 'flush'
        $out.Flush($true)
    } catch {
        $failure = "io $stage $($_.Exception.GetBaseException().HResult -band 0xffff)"
    } finally {
        try { $out.Dispose() } catch {
            if (!$failure) { $failure = "io close $($_.Exception.GetBaseException().HResult -band 0xffff)" }
        }
    }
    if ($failure) { $failure }
    return
}

if ($env:EA_UID -notmatch '^[A-F0-9]{16}$') { throw 'Bad UID' }
$apps = @(Get-PnpDevice -PresentOnly | Where-Object {
    $_.InstanceId -match '^USB\\VID_1D50&PID_(0121|0122|0101)\\' -and
    $_.InstanceId.EndsWith("\"+$env:EA_UID,[StringComparison]::OrdinalIgnoreCase)
})
if ($apps.Count -ne 1) { throw 'Missing or ambiguous USB identity' }
$app = $apps[0].InstanceId
$location = PhysicalPath $app
if (!$location) { throw 'Missing physical USB location' }
$role = if ($app -match 'PID_0121') {'left'} elseif ($app -match 'PID_0122') {'right'} else {'dongle'}
if ($op -eq 'location') {
    $allowed = @{left=@('00030101','01010101');right=@('00030201','01010201');dongle=@('00030302','01010301')}
    if ($env:EA_TARGET -notin $allowed[$role]) { throw 'Unexpected PID' }
    $location
    return
}

if ($op -notin 'identify','legacy' -or $env:EA_PORT -notmatch '^COM[0-9]+$') { throw 'Invalid legacy request' }
$products = @{left='ErgoAstra Left';right='ErgoAstra Right';dongle='ErgoAstra ESP32-S3'}
$targets = @{left='00030101';right='00030201';dongle='00030302'}
if ((Get-PnpDeviceProperty -InstanceId $app -KeyName DEVPKEY_Device_BusReportedDeviceDesc).Data -cne $products[$role]) {
    throw 'Not a supported legacy EA3 product'
}
$ports = @(Get-PnpDevice -PresentOnly -Class Ports | Where-Object FriendlyName -Like "*($env:EA_PORT)")
if ($ports.Count -ne 1) { throw 'Missing or ambiguous COM port' }
$bridge = $role -eq 'dongle'
if ($bridge) {
    if ($ports[0].InstanceId -notmatch '^USB\\VID_1A86&PID_55D3\\') { throw 'Expected EA3 UART0 bridge' }
    $receivers = @(Get-PnpDevice -PresentOnly | Where-Object {
        $_.InstanceId -match '^USB\\VID_1D50&PID_0101\\' -and
        (Get-PnpDeviceProperty -InstanceId $_.InstanceId -KeyName DEVPKEY_Device_BusReportedDeviceDesc).Data -eq $products.dongle
    })
    if ($receivers.Count -ne 1) { throw 'Legacy UART requires one ESP32-S3 receiver' }
} elseif ((PhysicalPath $ports[0].InstanceId) -ne $location) { throw 'Wrong CDC port' }
$serial = [IO.Ports.SerialPort]::new($env:EA_PORT,115200)
$serial.DtrEnable = !$bridge
$serial.RtsEnable = $false
$serial.WriteTimeout = 1000
try {
    $serial.Open()
    $nonce = [Guid]::NewGuid().ToString('N').Substring(0,16)
    $text = ''
    for ($i=0; $i -lt 8; $i++) {
        $serial.Write("$([char]3)`rea3_update_id $nonce`r")
        Start-Sleep -Milliseconds 350
        $text += $serial.ReadExisting()
        if ($text -match "EA3-UPDATE/1 $role nrf24l01 (v\d+\.\d+\.\d+) $nonce\r?\n") {
            if ($op -eq 'legacy') {
                if ($targets[$role] -ne $env:EA_TARGET) { throw 'Role changed' }
                $serial.Write("ea3_update_uf2 $role $nonce`r")
            } else {
                @{uid=$env:EA_UID;target=$targets[$role];version=$Matches[1];build='legacy';legacy=$env:EA_PORT} | ConvertTo-Json -Compress
            }
            return
        }
    }
    throw 'EA3 legacy handshake failed'
} finally { $serial.Dispose() }
