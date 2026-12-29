# Glass release and recovery

**Pre-release.** Verify the signed kit, optional close permission and removal in a disposable Windows 11 VM before distribution. Building a kit never starts deployment.

## Install, update or uninstall with Glass Setup

1. Get the complete signed Windows x64 kit from a trusted publisher. Before extracting, compare the ZIP’s SHA-256 with the value you received through an independent trusted channel. Stop if it differs. Extract all eight files to one local folder. Keep this folder for updates and recovery. Avoid cloud folders, links and paths containing square brackets.
2. Verify **GlassSetup.exe** against the expected publisher under **Properties → Digital Signatures**. Compare its SHA-256 with the value the publisher provided independently. Stop if either check fails.
3. Double-click **GlassSetup.exe** from your ordinary Windows account. Setup detects the installed version. Choose the review button for your action. You can cancel at this stage without changing Glass or Windows.
4. Read the confirmation and select **Yes** to proceed. Leave setup open until it verifies the result. If Setup displays a recovery ID and receipt hash, save them privately. Keep the matching files under `%LOCALAPPDATA%\Glass.Recovery`.

| Situation | What to do |
| --- | --- |
| First installation | Choose **Review install**. Windows requests permission to create or verify a restore point. If you created one through **Create a restore point** within the last hour, tick the box to use it. The helper verifies the latest matching manual event. If the checkpoint fails, setup stops before package installation. Review the separate [administrator close option](#closing-administrator-windows) before proceeding. |
| Start using Glass | Open **Glass** from Start. Right-click the clock and select **Settings**. Choose integrations under **Plugins**. Choose **Codex setup and usage** for local Codex or **Accounts** for the Spotify, Discord and Gmail guides. Set your location in **Weather**, displays in **Pills** and colours in **Appearance**. Launch at sign-in is optional. Exit with **Ctrl + Alt + Shift + G**. |
| Check for updates | Choose **Settings → About → Check now**. Private [update options](../docs/updates.md) require GitHub CLI and repository access. **View updates** opens the releases page. |
| Update | Open the newer kit. Setup checks for a saved, signed recovery kit. If none is available, click **Choose previous kit** and select `Release.json` from the installed version's kit. For older kits without a launcher, paste the **Release.json SHA-256** from your trusted recovery guide. Choose **Review update**. Running Glass restarts, resetting in-memory timers. If already closed, it stays closed. |
| Uninstall | Open the matching kit for the installed version. Unlink accounts first if desired. Turn off launch at sign-in and exit Glass. Confirm the Windows taskbar is back. Choose **Review removal** and approve removal of the close task if prompted. Setup preserves the signed package, preferences and supported cached files in the private recovery folder. Sign-in sessions may be lost. Optional Codex hooks and separately installed certificates stay in place. See the separate removal options below. |

**If setup stops**, keep the kit and any transaction folder. If the setup file is untrusted, contact the publisher. If Windows blocks running signed scripts, consult your administrator about the [Windows PowerShell execution policy](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_execution_policies?view=powershell-5.1). Setup never changes that policy or imports certificates.

**Private test builds.** A self-signed test certificate is only appropriate for controlled testing. An administrator must independently verify the exact public certificate and its fingerprint before approving local trust in **Local Computer → Trusted People**. This affects all users of that PC. Never add a test signer to Trusted Root Certification Authorities or distribute a private signing key. For a public release, use a publisher already trusted by recipients. See [Microsoft's MSIX certificate guidance](https://learn.microsoft.com/en-us/windows/msix/package/create-certificate-package-signing).

## Routine updates

Use the new signed kit in 64-bit Windows PowerShell at normal user permissions. Verify its controller and release digest as described below. Supply the old signed kit that matches the installed version, even if a newer build has been staged. Start with a dry run.

```powershell
$update = @{
    Action = 'Install'
    ReleaseHash = $releaseHash
    PreviousRelease = $oldFolder
    PreviousHash = $oldHash
    Restart = $true
}
.\Manage-Glass.ps1 @update -WhatIf
.\Manage-Glass.ps1 @update
```

Glass checks the live supervisor, version, signer and taskbars before closing. It waits for Explorer, saves and verifies a private copy of the previous package, settings and cached pictures, then applies the new version in place. The controller checks the registered files and preserved data before opening Glass and verifying desktop coverage. Windows stays running. No new System Restore checkpoint is needed for a verified routine upgrade. Keep the recovery ID and receipt hash.

On a failed handoff, the controller attempts in-place recovery with the pinned previous MSIX. It stops if identity, closure or data preservation cannot be confirmed. It never forcibly terminates apps. If the desktop is unresponsive use **Ctrl+Alt+Shift+R** for emergency recovery. Keep both kits and the recovery snapshot.

## Checking a manual restore point

For a first install after a user-created manual restore point, supply `-ManualPointRecord` with the Application event record number from Windows System Restore event 8194. The elevated helper requires the Windows System Protection process, a recent creation time within the preceding hour and a matching live System Restore entry. This checks an existing point without changing the system creation interval. The receipt retains the event number and sequence. Omit the option for the usual new checkpoint.

## Closing administrator windows

**Allow closing administrator windows (optional)** starts off on a fresh install. Setup preselects it on updates when it detects your existing permission. Windows asks for administrator approval to register an on-demand Task Scheduler task for the same Windows account. Approving with another account cannot grant this permission. Declining leaves Glass installed.

The desktop and supervisor stay unelevated. If Windows denies a direct close request, the task can run the signed `glass-close.exe` for one eligible window without another approval prompt. The task has no triggers or command-line arguments. The helper accepts one verified request, posts `WM_CLOSE` and exits. An app can still ask you to save or refuse to close. Protected windows may require closing from the app itself.

To change this later, open the installed version’s **GlassSetup.exe → Manage permission**. Choose **Enable** or **Disable**, select **Review permission** and approve the change. Glass can keep running. In the signed controller, use `-Action EnableClose` or `-Action DisableClose` with the matching release hash. Command-line installs and updates request this permission only with `-EnableAdminClose`.

Setup removes the previous task before replacing or removing the package. If it cannot verify or remove the task, the package change stops. An update can prompt once to remove the old task and again to enable the new one. After rollback or an interrupted update, check the installed version and use its kit to re-enable the permission if needed.

## Build a release

Use 64-bit Windows PowerShell 5.1 for the built-in Appx and System Restore commands. The release build needs Windows SDK 10.0.26100.0 and an existing code signing certificate with its private key accessible through the current user's Personal store. The build never adds trust roots, changes execution policy or requests antivirus exclusions.

Run `.\packaging\Test-GlassSigning.ps1` for offline checks of signing arguments, failed verification and missing timestamps. The fixtures use no keys or external services.

Run `powershell.exe -NoProfile -NonInteractive -STA -File .\packaging\Test-GlassSetup.ps1` from the workspace root. The test compiles a temporary unsigned launcher, checks its release metadata and verifies that setup rejects its signature. It checks offscreen WPF screens and exercises cancellation, failure and completion with a synthetic controller. It never invokes the signed deployment controller.

The build uses the Windows .NET Framework compiler for the x64 GUI launcher. The signed launcher pins the signed setup script and release record hashes. The script verifies the launcher, controller, restore helper and package, and holds the kit open while the original controller runs. Use the [ZIP export procedure](#export-a-setup-zip) below to prepare the files for distribution.

For a private rehearsal, [New-GlassSigner.ps1](New-GlassSigner.ps1) creates a dedicated non-exportable signing key in the user's Personal store only. Run it once and retain that identity for updates. Supply its thumbprint and the reviewed executable hash to the build with `-StageSelfSigned`. This creates a `target\Pending-Glass-…` folder including the public Glass.cer. It checks for the expected signer and reports an untrusted chain explicitly. Keep the signing key private. The controller and rehearsal still require valid Windows trust for all signed inputs. Check the release record digest independently and verify Windows trust in the disposable guest before deployment. A pending package must never be treated as an approved installation.

For distribution, obtain a publicly trusted code signing identity and the approved RFC 3161 timestamp URL from your provider. The publisher build uses [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) with SHA-256 signatures and timestamps for the executables, PowerShell scripts and MSIX. It requires Windows machine trust, online revocation checks and third-party roots in `LocalMachine\AuthRoot` for both the signing and timestamp chains. Any SignTool warning or missing timestamp stops the build. These checks cannot issue a certificate or establish trust on another computer. Verify the kit in a clean Windows guest with no Glass test certificate before distribution.

After reviewing the frozen release builds of `glass.exe` and `glass-close.exe`, supply both independently recorded SHA-256 hashes and the selected certificate's thumbprint to [Build-Glass.ps1](Build-Glass.ps1). The SDK tools sign only copies. The build sets the [manifest](AppxManifest.xml) publisher from the certificate. The manifest version must match the workspace version plus a fourth zero.

```powershell
$build = @{
    Thumbprint = $certificateThumbprint
    ExecutableHash = $approvedBuildHash
    CloseHelperHash = $approvedCloseHash
}
# Use exactly one command for the chosen build.
.\packaging\Build-Glass.ps1 @build -StageSelfSigned
.\packaging\Build-Glass.ps1 @build -TimestampServer $approvedTimestampUrl
```

Keep the new `target\Glass-<version>-<id>` folder and the independently recorded SHA-256 of its `Release.json`. That digest authenticates the expected hashes, signer and identity only when received through a trusted channel. A failed build folder is unusable. Keep the prior signed release until rollback has been rehearsed. The updater pins the installed signer and publisher. Moving from a local test signer to a public certificate requires a separately rehearsed migration because the package identity can change.

The payload contains both signed executables, manifest and local artwork. The `Glass.Desktop` x64 package runs under the current user. Full trust permits Win32 APIs without granting administrative rights. The manifest declares outbound network access, media sessions and notification listening. Windows alerts still require explicit consent in Glass. One Windows startup task named `GlassDesktop` defaults to off. The separate close task requires approval. Glass creates no service, Run key or Startup folder shortcut.

## Export a setup ZIP

From the workspace root, run [Export-GlassSetup.ps1](Export-GlassSetup.ps1) in Windows PowerShell 5.1 using the same source revision that built the signed kit. Set `$kit` to its full local folder path and `$destination` to an existing output folder on a fixed drive. Supply the approved SHA-256 digests for `GlassSetup.exe` and `Release.json` and the expected signer thumbprint. Obtain these independently of the kit being checked.

```powershell
$export = @{
    Kit = $kit
    SetupHash = $setupHash
    ReleaseHash = $releaseHash
    Thumbprint = $certificateThumbprint
    Destination = $destination
}
.\packaging\Export-GlassSetup.ps1 @export
```

The helper runs [Test-GlassSetup.ps1](Test-GlassSetup.ps1) in read-only kit mode. It checks the signed launcher, scripts, release metadata, package and embedded guide. It writes exactly these eight files at the ZIP root and reads each entry back to verify its name and SHA-256 before publishing it.

- `GlassSetup.exe`, `Setup-Glass.ps1`, `Manage-Glass.ps1` and `New-GlassRestorePoint.ps1`
- `Test-GlassDeployment.ps1`, `Glass.msix`, `Release.json` and the matching [accounts.html](../docs/accounts.html)

The version comes from the release record. For example, `0.1.32.0` produces `Glass-0.1.32-Windows-x64.zip`. An existing archive is never overwritten. The helper prints the ZIP’s SHA-256. Publish that value, the launcher and record hashes and the expected publisher separately through a trusted channel. Share only the verified ZIP. Keep staging folders, certificates, keys, settings and recovery records private. Export never starts Glass or deployment. Follow the [private release workflow](../docs/updates.md#publish-a-private-build) to publish a verified kit.

## Sign-in and exit

Before signing, run `powershell.exe -NoProfile -NonInteractive -File .\packaging\Test-GlassPreparation.ps1 -ValidatePackage` after a frozen release build. This uses a disposable folder under `target` for recovery fixtures and an unsigned schema check. It does not run or register Glass.

Use the signed controller to install after it verifies a fresh restore point. Verify the transaction and test manual launch and exit before opting in at **Settings → Apps → Startup → Glass**. That same switch turns sign-in off. Windows schedules the launch. The supervisor starts as soon as Explorer has a visible taskbar, waits for responsive Glass bars on the affected monitors, then hides Explorer's bars temporarily. A second launch exits while the supervisor is running. If coverage fails it attempts to restore the Windows bars and close the child.

In packaged Glass, search Settings for **Startup** to read and change the Windows startup task. Policy-controlled switches are read-only. If disabled by the user in Windows, follow the link to Windows Startup settings.

Right-click the bar and choose **Exit Glass** or use **Ctrl + Alt + Shift + G**. This ends the current session only. The packaged supervisor separately owns **Ctrl + Alt + Shift + R** for emergency recovery even when the UI stops processing input. A conflict prevents the takeover. On emergency the supervisor tries to show Explorer first and asks the UI to close. A completely hung UI may still need Task Manager. If both processes fail, use the verified portable recovery tool described in [the trial guide](../docs/trials.md). Neither shortcut relies on a startup service.

After an unexpected nonzero UI exit, the packaged supervisor can relaunch once after a confirmed handoff and restoration on a safe, visible desktop. Failed handoff, lost coverage with a hung UI, restoration errors, emergency exit, normal exit and a failed save after intentional quit do not trigger a retry. The supervisor also checks for shutdown and changed coverage before retrying. Each new manual launch or sign-in starts a new session.

Packaged sessions have no ongoing performance sampler or event journal. Errors and the first Rust panic can write local reports under LocalState\Errors. Each of three files is limited to 1 MiB. Reports include Unix time, version, process ID, fixed event and result codes. Panic reports include file name, source location and relative frames inside Glass. The supervisor can record an abnormal process exit even if Rust did not panic. A simultaneous crash or inaccessible disk can leave no record. Portable trials keep their separate opt-in diagnostics.

Turn off startup, search Settings for **Uninstall Glass** and choose **Review → Open setup**. Glass checks its saved kit before handing off to Setup and exiting. Check that the Windows taskbar and Alt+Tab are back. Select **Review removal**. If the kit cannot be opened, exit and run the matching original **GlassSetup.exe**. The Windows Installed apps shortcut is offered only when Glass can rule out a separate close task. Direct Windows removal can discard packaged data.

After you confirm installation or an update, Setup keeps the eight verified kit files in `%LOCALAPPDATA%\Glass.Updates\Glass-<version>`. In-app downloads also keep the release ZIP. A failed setup can leave a staged kit. Removing Glass preserves these kits and the private backups under `%LOCALAPPDATA%\Glass.Recovery` for rollback. Keep them private. Removing these folders manually removes their recovery options.

## Inspect and deploy

Use a standard user shell in the signed release folder. Confirm the controller's valid Authenticode signature, expected publisher and hash against the trusted record **before** running it. Ignore any untrusted instructions to bypass a policy. [Manage-Glass.ps1](Manage-Glass.ps1) requires the independent release record digest as `$releaseHash`. `Inspect` compares any existing registration to this exact release. For an update use `Install -WhatIf` with the previous release arguments instead.

```powershell
.\Manage-Glass.ps1 -Action Inspect -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash -WhatIf
```

The installation and rollback checks include Windows 11, a Microsoft-signed x64 `VCRUNTIME140.dll` and at least 256 MiB free on system, local data, package and temporary volumes. Use fixed local paths without links or wildcard characters. Keep Glass closed unless using `-Restart`. The `-WhatIf` option skips closing Glass, backup, elevation, restore point creation and registration. It cannot confirm that System Protection will accept a new checkpoint.

For an authorised VM rehearsal, select **one** action per invocation. Supply the absolute directory and record digest of the older signed kit for an update.

```powershell
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash -PreviousRelease $oldFolder -PreviousHash $oldHash
.\Manage-Glass.ps1 -Action Remove -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Remove -ReleaseHash $releaseHash -RemoveCodex -CodexHash $originalHelperHash
.\Manage-Glass.ps1 -Action Rollback -ReleaseHash $releaseHash -Snapshot $snapshotId -SnapshotHash $snapshotHash
```

The optional Codex removal needs the original CODEX_HOME and the independent SHA-256 recorded when registering the helper. It refuses modified registrations, ownership mismatches, changed binaries and linked paths. Run with `-WhatIf` for a preview. If removal of the helper fails after removing Glass, it can be retried with the same release. Recovery snapshots, personal signing keys and the development workspace remain intact. Direct Windows uninstall leaves the separate Codex registration in place.

For a first installation only, optionally add `-TrialSettings $path -TrialSettingsHash $settingsHash -TrialPhotosHash $photosHash` to the dry run and approved install. Supply the absolute trial `desktop-…\preferences\settings.json` path and independently recorded SHA-256 values. Omit the photo hash to skip the adjacent `news-photos.cache`. The controller checks the inputs, preserves the originals and imports copies after registration. It refuses to overwrite different files. The bounded photo cache and interrupted writes are preserved alongside settings in recovery snapshots. Only the complete validated cache can be restored automatically.

The controller checks the pinned package digest, Windows signature, publisher, manifest identity, target architecture and executable bytes. It rejects other registrations and refuses to force-close apps. Installation and updates use the current user's MSIX registration. Updates require a higher version and the signed previous package matching the installed executable. Keep the recovery ID and `Snapshot.json` digest printed before the first package change.

First installation and explicit rollback requiring reinstallation use [New-GlassRestorePoint.ps1](New-GlassRestorePoint.ps1) with UAC. The helper requires a verified checkpoint before registration changes and leaves protection settings alone. Routine updates, their automatic in-place recovery and removal are independent of System Restore.

## Recover without the Glass interface

Packaged preferences live in `%LOCALAPPDATA%\Packages\<package family>\LocalState\settings.json`. A normal unpackaged launch uses `%LOCALAPPDATA%\Glass\settings.json` and is outside the package lifecycle. A diagnostic `--trial` redirects preferences to its fresh trial directory. The controller preserves a private per-operation snapshot under `%LOCALAPPDATA%\Glass.Recovery\<id>`. A sibling `Deployment.lock` prevents overlapping changes. Each snapshot records the operator, shell baseline, previous release when present, hashes and unmodified preferences. `Notes.json` holds a separate task and agenda export when readable. Interrupted settings writes are copied separately and never applied automatically. A corrupt file may only have a raw copy. Keep these snapshots private. They may contain personal notes, app paths and feed details. The controller does not delete them.

**Account recovery.** Glass Setup excludes the package’s `LocalCache` from recovery snapshots. This cache contains any Windows-encrypted Spotify and Gmail refresh tokens and the plain-text files written by paired local helpers. Normal package removal clears the cache. After restoration, you may need to reconnect accounts or have a trusted helper publish a fresh reading. Discord desktop can approve the saved application ID again without a prompt. Glass stores no Discord token.

**Before removal**, use **Settings → Accounts** to disconnect or unlink any accounts you want Glass to forget. Disabling a plugin preserves its saved sign-in. To revoke the provider’s grant as well, follow the [account guide](../docs/accounts.html). For Gmail, review the app under [Google Account connections](https://myaccount.google.com/connections). Stop local helpers separately so they no longer write data.

| Situation | Recovery action |
| --- | --- |
| Cancel or interrupted install | Check registration and the transaction directory. `RestorePoint.txt` records the verified point and `Completed.txt` marks completed postchecks. Missing completion requires inspection. Use `Remove` for a registered failed first install. |
| Unsuccessful update | If the older build remains intact, keep it. Otherwise use `Rollback` in the same release kit with the pre-update snapshot ID and recorded hash. |
| Reinstall after removal | Use `Rollback` with the removal snapshot. The prior signed package and its trusted digest must still validate. |
| Partial rollback | Recheck registration. The controller preserves conflicting settings. Repeat with the original snapshot when the target is absent or the recovered version has no settings. A fresh point may be rate-limited. |
| Kit unavailable or trust expired | Close Glass. Confirm the exact package identity and preserve its LocalState folder privately before using Windows Settings → Apps → Installed apps. Use Task Manager only for the verified Glass process if normal exit fails. |

Rollback validates the previous package and preferences before removing a failed newer registration. It backs up the current state first and reinstalls the verified prior package without assuming in-place downgrade support. Preference recovery checks the version 1 envelope and digest, stages a new file and refuses to overwrite different data. The Rust loader performs full semantic validation on a later authorised launch. Windows System Restore remains a separate last resort for wider system damage.

## Rehearse one phase at a time

Use a disposable Windows guest. Create and retain a hypervisor checkpoint first. [Test-GlassDeployment.ps1](Test-GlassDeployment.ps1) checks the guest name and requires the checkpoint label as an operator acknowledgement. It cannot verify VM isolation or inspect the hypervisor checkpoint. Verify the rehearsal script's signature and hash against the trusted release record before starting it. It checks the signatures and hashes of the controller and helper, and never applies a package change or launches Glass.

From the signed kit in the guest, fill in the actual guest name, checkpoint label and independently saved release hash. `Refusals` requires a clean account. It checks an install dry run, rejection of an incorrect digest and rollback without a snapshot, and absence of registration before and after.

```powershell
$guest = @{
    DisposableGuest = 'GLASS-VM'
    VmCheckpoint = 'clean-before-glass'
    ReleaseHash = $releaseHash
}
.\Test-GlassDeployment.ps1 @guest -Phase Refusals
```

Choose a single authorised controller action above. Immediately after it, keep Glass closed and use the new transaction's printed ID and digest. For rollback, use the new rollback receipt to check the outcome. Retain the original receipt for recovery.

```powershell
$receipt = @{
    Snapshot = $snapshotId
    SnapshotHash = $snapshotHash
}
.\Test-GlassDeployment.ps1 @guest @receipt -Phase Install -VerifyPoint
```

- Select `Install`, `Upgrade`, `Rollback` or `Remove` to match the completed transaction. Each checks the pinned backup, completion markers, shell setting, current registration and expected settings. Removal also checks the old executable is closed and the Start entry is gone. Let the Windows index refresh before repeating a failed shortcut check.
- Use `-VerifyPoint` only when a point was created. This requests separate confirmation and UAC for a signed, read-only lookup of the transaction, creation time and sequence. Without it, `Recorded` confirms only the saved record. A missing or expired point blocks a live verification.
- After a denied prompt or interruption, choose `Interrupted` without `-VerifyPoint`. It requires a valid receipt without a completion marker and reports the registration it can authenticate. `Progress.log` records the last attempted stage. These markers are advisory. Compare the actual registration and backed-up data before recovering. An interruption before the receipt is printed requires manual inspection.
- In a second guest account, check `Isolated` with only the guest arguments to verify that account has no Glass registration. Recheck after reboot. Keep real installs, fault injection and recovery separate from inspection.

For a direct read-only check of a version 2 receipt, use `.\Manage-Glass.ps1 -Action Verify -ReleaseHash $releaseHash @receipt` from the same signed kit. Verification compares bytes at the time of inspection. Launching Glass or editing preferences first can invalidate that comparison.

## Release gates

The rehearsal never initiates a restart. After a separately authorised guest reboot, add `-AfterReboot` to a closed-app install or removal check to require a boot later than the snapshot. For sign-in testing, verify the closed installation first, opt in, and use `-Phase Startup -AfterReboot @guest @receipt` after a subsequent guest boot. This verifies the two processes, parent relationship, session, path and timing. Observing that pair alone cannot prove what initiated the launch.

In a checkpointed VM, exercise the following with a second user and seeded settings, launcher pins, notes and events. Retain before and after evidence without credentials or unrelated user data.

- Reject malformed hashes, a changed package, a different signer, an untrusted runtime, linked paths, missing previous media, insufficient space and an active writer. Check that cancellation and `-WhatIf` leave package registration and Windows protection unchanged.
- Test denied checkpoint approval, disabled protection, throttling, stale points and a successful fresh point. Confirm no attempted package change on refusal.
- Test enabling, declining and removing the close permission. Verify a normal thumbnail close, an eligible administrator window, a cancelled save prompt and rejection of a changed target. Check that updates retire the previous task, uninstall leaves no task for this account and other accounts are unaffected.
- Verify the loaded path, publisher, version, permission prompts, editable settings, ordinary exit, overlay exit and forced termination. Check Explorer, stock taskbars, Windows shortcuts and startup before and after.
- In the guest, check initial startup off, manual launch, duplicate launch, the exit chord, loss of either process, delayed displays and Explorer restart. After opting in, measure actual time from sign-in to both bars over several boots. Test disabling startup and uninstalling with a populated photo cache. Confirm Windows retains no Glass startup entry or package after removal.
- Interrupt backup, package update, rollback and settings recovery separately. Try corrupt or conflicting preferences. Confirm the original snapshot survives. Verify successful rollback by comparing both executable and saved data.
- Remove without opening Glass. Check package, shortcut and process absence, retained exports and second-user isolation. Reboot and repeat. Block release on unexplained changes or data loss.
