# Windows write safeguards

**English** | [简体中文](WRITE_SAFETY.zh-CN.md)

> [!IMPORTANT]
> AI models wrote all current project documentation. Human editing and proofreading are still pending. The documentation may contain errors or omissions. Read it critically and verify key details before taking action. Human editors will revise and proofread the documents in stages.

For EA3 and EAair v0.5.4 EAU1, the Rust CLI handles HID, USB location, disk matching, UF2, sessions and reconnection. Each flashing step runs in a separate process with a timeout. Legacy serial migration still uses embedded PowerShell.

1. **Locate the boot drive.** The updater uses Configuration Manager to trace USBSTOR back to the physical port and matches the disk number to a removable FAT volume. Before switching devices, it checks that Windows has released the previous USB storage device.
2. **Confirm the volume.** At mount time and again before file creation, the updater requires two consecutive observations of the same volume. It checks the port, disk number, volume serial number, drive letter and Board-ID. The EAair receiver accepts `nRF52840-nicenano` and `nRF52840-pca10059-v1` boot drives and verifies the bootloader UID.
3. **Create the file.** Both models use the volume GUID path. A transient volume error triggers another identity check. The updater makes at most three attempts to create the file and never overwrites an existing file.

File creation attempts are counted separately from a repeat flash after a write failure. The target application must reconnect and pass version and Build ID checks. For interruptions, see [recovery rules](../README.md#after-an-interruption).
