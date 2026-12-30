# Glass release and recovery

**Pre-release.** Verify the signed kit, optional close permission and removal in a disposable Windows 11 VM before distribution. Building a kit never starts deployment.

## Install, update or uninstall with Glass Setup

Get the signed Windows x64 installer from a trusted publisher. Check its SHA-256 against the value supplied independently and verify the executable’s publisher under **Properties → Digital Signatures**. Stop if either check fails. Use a local folder without links, cloud redirection or square brackets.

Double-click **Glass-Setup-0.1.50.exe** from your ordinary Windows account. If you received a ZIP, verify it and extract the entire archive to a new folder. Keep the eight setup files and any bundled `Recovery` folder together. Verify and open **GlassSetup.exe**.

1. **Welcome** — Choose **Get started**. Both fresh installs and manual upgrades follow these five steps.
2. **Preferences** — Choose whether Glass starts at sign-in. This defaults to on for new installations. Upgrades preserve the current choice. Review the optional [administrator close permission](#closing-administrator-windows). Keep **Windows restore point** selected for an automatic request, use a point you created in the last hour or clear the option to skip it.
3. **Review** — Choose **Install Glass** or **Update Glass** after checking your choices. If Windows cannot make a restore point, you can **Try again**, **Open System Protection** or **Continue without restore point**. Setup rechecks the package and saves its own recovery files either way. Upgrades back up the installed version and settings. Running timers reset if Glass restarts.
4. **Accounts** — Select **Open Glass** beside Spotify or Discord and choose **Connect** to review provider access. **Guide** opens illustrated steps in Setup. Gmail has a separate **Set up** button. Return to Setup and select **Continue** when finished. All services are optional.
5. **Finish** — **Launch Glass when finished** is checked by default. Clear it before selecting **Finish** to keep the Windows taskbar. If Glass is already running, Finish leaves it open. Expand **Backup details** for the private recovery receipt. Press **Ctrl + Alt + Shift + G** to exit Glass.

**Already installed?** Open the matching installer for **Manage Glass**. Choose **Set up accounts**, **Administrator window closing** or **Review uninstall**. After confirmation, Setup requests a clean exit and verifies the Windows taskbar before removing a running Glass installation. See [uninstall and recovery](#uninstall-from-glass). To check for new versions, open **Settings → About → Check now**. **View updates** opens the releases page. Private [update options](../docs/updates.md) require GitHub CLI and repository access.

**Backup unavailable.** Setup automatically verifies the saved kit or a matching backup. The extracted ZIP also supports a previous installer folder beside the new one. If verification fails, the update stays blocked. When offered, use **Locate original installer** to select the installed version’s `GlassSetup.exe`. For older versions without a launcher, such as 0.1.25, use the matching private `-Upgrade.zip` including `Recovery`.

**If setup stops**, keep the kit and any transaction folder. If the setup file is untrusted, contact the publisher. If Windows blocks running signed scripts, consult your administrator about the [Windows PowerShell execution policy](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_execution_policies?view=powershell-5.1). Setup never changes that policy or imports certificates.

## Optional account setup

Glass works without connected accounts. Setup offers guides and opens the selected page in Glass. It never collects service credentials. An update keeps your existing choices.

1. Right-click the Glass clock and choose **Settings → Accounts** to start or return later. Pick one service. You can skip the others or close Settings at any time.
2. Follow the guide for [Spotify playlists](../docs/accounts.html#spotify), [Discord](../docs/accounts.html#discord) or [Gmail](../docs/accounts.html#gmail). If the plugin is off, enable it in **Settings → Plugins**. For local Codex, choose **Plugins → Codex setup and usage** instead.
3. Enter a public application or client ID only if Glass shows an empty ID field. Keep passwords, tokens, client secrets and downloaded credentials out of Glass. Check the requested access in the provider’s own sign-in window before approving. You can decline and try again later.
4. To stop using a connection, choose **Disconnect** or **Unlink** in **Accounts**. Turning off a plugin keeps its sign-in. To withdraw the provider’s grant, follow the removal steps in the [account guide](../docs/accounts.html).

**Startup** is independent of your accounts. Search Settings for **Open Glass at sign-in** to turn it on or off. **Weather**, **Pills** and **Appearance** contain location, display and colour settings.

**Private test builds.** A self-signed test certificate is only appropriate for controlled testing. An administrator must independently verify the exact public certificate and its fingerprint before approving local trust in **Local Computer → Trusted People**. This affects all users of that PC. Never add a test signer to Trusted Root Certification Authorities or distribute a private signing key. For a public release, use a publisher already trusted by recipients. See [Microsoft's MSIX certificate guidance](https://learn.microsoft.com/en-us/windows/msix/package/create-certificate-package-signing).

## Routine updates

For a command-line update, use the new signed kit in 64-bit Windows PowerShell at normal user permissions. Verify its controller and release digest as described below. Supply the old signed kit that matches the installed version, even if a newer build has been staged. Start with a dry run.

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

For a manual upgrade to 0.1.35 or later, add either `-EnableSignIn` or `-DisableSignIn` to both commands to request a change. Omit both to preserve the current choice. Automated and idle updates cannot change startup. A fresh command-line install accepts only `-EnableSignIn` and defaults to off.

Glass checks the live supervisor, version, signer and taskbars before closing. It waits for Explorer, saves and verifies a private copy of the previous package, settings and cached pictures, then applies the new version in place. The controller checks the registered files and preserved data before opening Glass and verifying desktop coverage. Windows stays running. No new System Restore checkpoint is needed for a verified routine upgrade. Keep the recovery ID and receipt hash.

On a failed handoff, the controller attempts in-place recovery with the pinned previous MSIX. It stops if identity, closure or data preservation cannot be confirmed. It never forcibly terminates apps. If the desktop is unresponsive use **Ctrl+Alt+Shift+R** for emergency recovery. Keep both kits and the recovery snapshot.

## Choosing a recovery option

On a fresh install, **Open System Protection** opens the Windows controls for the system drive. Glass leaves the settings and restore point interval alone. Where Windows policy explicitly disables System Restore, Setup explains that restriction. Otherwise Windows checks availability when it processes the request. If you create a point yourself, select the recent point option and try again. Choosing to continue after an approved install retries the installation. A missing manual point before review still requires the normal review and installation step.

For command-line first installs, use `-SkipRestorePoint` to opt out. The controller rejects this switch with `-ManualPointRecord` or an existing installation. It records the decision as `Skipped` in the transaction check. The Glass recovery files cover Glass only. They do not provide Windows-wide recovery.

### Checking a manual restore point

For a first install after a user-created manual restore point, supply `-ManualPointRecord` with the Application event record number from Windows System Restore event 8194. The elevated helper requires the Windows System Protection process, a recent creation time within the preceding hour and a matching live System Restore entry. This checks an existing point without changing the system creation interval. The receipt retains the event number and sequence. Omit the option for the usual new checkpoint.

## Closing administrator windows

**Allow closing apps running as administrator** starts off on a fresh install. Setup preselects it on updates when it detects your existing permission. Windows asks for administrator approval to register an on-demand Task Scheduler task for the same Windows account. Approving with another account cannot grant this permission. Declining leaves Glass installed.

The desktop and supervisor stay unelevated. If Windows denies a direct close request, the task can run the signed `glass-close.exe` for one eligible window without another approval prompt. The task has no triggers or command-line arguments. The helper accepts one verified request, posts `WM_CLOSE` and exits. An app can still ask you to save or refuse to close. Protected windows may require closing from the app itself.

To change this later, open the installed version’s **GlassSetup.exe → Administrator window closing**. Choose **Enable** or **Disable**, select **Review permission** and approve the change. Glass can keep running. In the signed controller, use `-Action EnableClose` or `-Action DisableClose` with the matching release hash. Command-line installs and updates request this permission only with `-EnableAdminClose`.

Setup removes the previous task before replacing or removing the package. If it cannot verify or remove the task, the package change stops. An update can prompt once to remove the old task and again to enable the new one. After rollback or an interrupted update, check the installed version and use its kit to re-enable the permission if needed.

## Build a release

Use 64-bit Windows PowerShell 5.1 for the built-in Appx and System Restore commands. The release build needs Windows SDK 10.0.26100.0 and an existing code signing certificate with its private key accessible through the current user's Personal store. The build never adds trust roots, changes execution policy or requests antivirus exclusions.

Run `.\packaging\Test-GlassSigning.ps1` for offline checks of signing arguments, failed verification and missing timestamps. The fixtures use no keys or external services.

Run `powershell.exe -NoProfile -NonInteractive -STA -File .\packaging\Test-GlassSetup.ps1` from the workspace root. The test compiles a temporary unsigned launcher, checks its release metadata and verifies that setup rejects its signature. It checks offscreen WPF screens and exercises cancellation, failure and completion with a synthetic controller. It never invokes the signed deployment controller.

The build uses the Windows .NET Framework compiler for the x64 GUI launcher. The signed launcher pins the signed setup script and release record hashes. The script verifies the launcher, controller, restore helper and package, and holds the kit open while the original controller runs. Choose a [standalone installer](#build-a-standalone-installer) for manual setup or [export a ZIP](#export-a-setup-zip) for the updater.

For a private rehearsal, [New-GlassSigner.ps1](New-GlassSigner.ps1) creates a dedicated non-exportable signing key in the user's Personal store only. Run it once and retain that identity for updates. Supply its thumbprint and the reviewed executable hash to the build with `-StageSelfSigned`. This creates a `target\Pending-Glass-…` folder including the public Glass.cer. It checks for the expected signer and reports an untrusted chain explicitly. Keep the signing key private. The controller and rehearsal still require valid Windows trust for all signed inputs. Check the release record digest independently and verify Windows trust in the disposable guest before deployment. A pending package must never be treated as an approved installation.

For distribution, obtain a publicly trusted code signing identity and the approved RFC 3161 timestamp URL from your provider. The publisher build uses [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) with SHA-256 signatures and timestamps for the executables, PowerShell scripts and MSIX. It requires Windows machine trust, online revocation checks and third-party roots in `LocalMachine\AuthRoot` for both the signing and timestamp chains. Any SignTool warning or missing timestamp stops the build. These checks cannot issue a certificate or establish trust on another computer. Verify the kit in a clean Windows guest with no Glass test certificate before distribution.

Keep the [publisher registration variables](../docs/provider-setup.md) set across compilation and packaging. After reviewing the frozen release builds of `glass.exe` and `glass-close.exe`, supply both independently recorded SHA-256 hashes and the selected certificate's thumbprint to [Build-Glass.ps1](Build-Glass.ps1). The SDK tools sign only copies. The build sets the [manifest](AppxManifest.xml) publisher from the certificate. The manifest version must match the workspace version plus a fourth zero.

```powershell
$build = @{
    Thumbprint = $certificateThumbprint
    ExecutableHash = $approvedBuildHash
    CloseHelperHash = $approvedCloseHash
}
# Use exactly one command for the chosen build.
.\packaging\Build-Glass.ps1 @build -StageSelfSigned
.\packaging\Build-Glass.ps1 @build -StageSelfSigned -PreviousRelease $oldFolder -PreviousHash $oldHash
.\packaging\Build-Glass.ps1 @build -TimestampServer $approvedTimestampUrl
```

Use the second command only for a private manual upgrade. Supply the previous kit’s full local folder and the independently verified SHA-256 of its `Release.json` together. The build requires an older x64 Glass release with the same publisher and signer. It verifies the signed package and binds `RecoveryVersion` and `RecoveryHash` into the new launcher’s release record.

Keep the new `target\Glass-<version>-<id>` folder and the independently recorded SHA-256 of its `Release.json`. That digest authenticates the expected hashes, signer and identity only when received through a trusted channel. A failed build folder is unusable. Keep the prior signed release until rollback has been rehearsed. The updater pins the installed signer and publisher. Moving from a local test signer to a public certificate requires a separately rehearsed migration because the package identity can change.

The payload contains both signed executables, manifest and local artwork. The `Glass.Desktop` x64 package runs under the current user. Full trust permits Win32 APIs without granting administrative rights. The manifest declares outbound network access, media sessions and notification listening. Windows alerts still require explicit consent in Glass. The manifest registers one disabled Windows startup task named `GlassDesktop`. On a confirmed fresh install, Setup requests activation of this task only if the sign-in box is checked. The separate close task requires approval. Glass creates no service, Run key or Startup folder shortcut.

## Portable desktop

Build with the same provider environment as the installer. Use a separate target directory to keep the desktop binaries apart.

```powershell
cargo build --frozen --release --bin glass -p glass --features glass-platform/portable --target-dir target\portable
```

Verify the unsigned hash and sign a copy of `target\portable\release\glass.exe` with the reviewed Glass identity. Verify its Windows signature, then archive only `Glass-Portable.exe`, [Portable.txt](Portable.txt) and the project licence. Keep the data folder out of the archive. Cross-check the extracted hashes. Publish this ZIP alongside the verified standalone installer under the matching [companion tag](../docs/updates.md), keeping the stable update ZIP separate.

## Build a standalone installer

Add `-Standalone` to the standard staging or publisher build. It requires Windows trust for the signer and excludes the private previous-release options. This example uses the `$build` inputs above for private staging. The build signs and verifies the extra EXE alongside the ordinary kit.

```powershell
.\packaging\Build-Glass.ps1 @build -StageSelfSigned -Standalone
```

For a separate read-only check, set `$kit` to the full build output folder. Supply the independently recorded SHA-256 hashes for `GlassSetup.exe`, `Release.json` and the standalone EXE respectively. The verifier checks the signatures and all eight embedded files without launching Setup.

```powershell
$single = Join-Path $kit 'Glass-Setup-0.1.50.exe'
.\packaging\Test-GlassStandalone.ps1 -Kit $kit -Standalone $single `
    -SetupHash $setupHash -ReleaseHash $releaseHash -StandaloneHash $standaloneHash `
    -Thumbprint $certificateThumbprint
```

On opening, the EXE verifies the kit in a new folder under `%LOCALAPPDATA%\Temp` and starts the ordinary launcher. Allow 72 MiB for staging. It attempts to remove only its own temporary files on exit. Confirming installation or update retains the verified eight-file kit in `%LOCALAPPDATA%\Glass.Updates\Glass-<version>` and private recovery data in `%LOCALAPPDATA%\Glass.Recovery`.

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

For example, `0.1.34.0` produces `Glass-0.1.34-Windows-x64.zip`. When the signed record specifies a private backup, export automatically adds `Recovery/Glass.msix` and `Recovery/Release.json` for ten files in `Glass-0.1.34-Windows-x64-Upgrade.zip`. Keep that archive private and use it only for manual upgrades. The [in-app update workflow](../docs/updates.md#publish-a-private-build) uses the standard eight-file ZIP.

Export never overwrites an archive, starts Glass or runs deployment. It prints the ZIP’s SHA-256. Distribute only a verified standard ZIP or standalone EXE. Publish its hash, the launcher and record hashes and the expected publisher separately through a trusted channel. Keep staging folders, certificates, keys, settings and recovery records private.

## Sign-in and exit

Before signing, run `powershell.exe -NoProfile -NonInteractive -File .\packaging\Test-GlassPreparation.ps1 -ValidatePackage` after a frozen release build. This uses a disposable folder under `target` for recovery fixtures and an unsigned schema check. It does not run or register Glass.

After a verified install or manual upgrade, the signed controller briefly activates the package for any requested startup change and reads the Windows task state. This operation runs independently of **Launch Glass when finished**. If Windows cannot confirm the request, the installation is kept. Check **Windows Settings → Apps → Startup → Glass** or use that switch to change startup later.

Windows schedules the launch when you sign in. The supervisor waits for Explorer’s taskbar, then checks for responsive Glass bars on the affected monitors before temporarily hiding Explorer’s bars. A second launch exits while the supervisor is running. If coverage fails it attempts to restore the Windows bars and close the child.

In packaged Glass, search Settings for **Startup** to read and change the Windows startup task. Policy-controlled switches are read-only. If disabled by the user in Windows, follow the link to Windows Startup settings.

Right-click the bar and choose **Exit Glass** or use **Ctrl + Alt + Shift + G**. This ends the current session only. The packaged supervisor separately owns **Ctrl + Alt + Shift + R** for emergency recovery even when the UI stops processing input. A conflict prevents the takeover. On emergency the supervisor tries to show Explorer first and asks the UI to close. A completely hung UI may still need Task Manager. If both processes fail, use the verified portable recovery tool described in [the trial guide](../docs/trials.md). Neither shortcut relies on a startup service.

After an unexpected nonzero UI exit, the packaged supervisor can relaunch once after a confirmed handoff and restoration on a safe, visible desktop. Failed handoff, lost coverage with a hung UI, restoration errors, emergency exit, normal exit and a failed save after intentional quit do not trigger a retry. The supervisor also checks for shutdown and changed coverage before retrying. Each new manual launch or sign-in starts a new session.

Packaged sessions have no ongoing performance sampler or event journal. Errors and the first Rust panic can write local reports under LocalState\Errors. Each of three files is limited to 1 MiB. Reports include Unix time, version, process ID, fixed event and result codes. Panic reports include file name, source location and relative frames inside Glass. The supervisor can record an abnormal process exit even if Rust did not panic. A simultaneous crash or inaccessible disk can leave no record. Portable trials keep their separate opt-in diagnostics.

### Uninstall from Glass

1. Disconnect any accounts you want Glass to forget.
2. In **Settings → About → Updates**, find **Uninstall Glass** and choose **Review → Open setup**. Glass verifies the saved installer and stays open during review. If the installer cannot be opened, run the matching original **GlassSetup.exe**.
3. To remove the optional status integration, select **Also remove the Glass helper for Codex**. Setup offers this only when it finds the helper and keeps it unchecked by default. Use the original `CODEX_HOME`. Setup knows the original helper fingerprint. For a different build, expand **Other helper build** and paste the SHA-256 you recorded during registration. Never use a hash derived from the current file as proof of its identity.
4. Choose **Review uninstall** and confirm. Changed hooks, foreign ownership, linked paths or a mismatched helper block the selected cleanup. Cancel or clear that choice if you prefer to keep the integration. If you enabled administrator window closing, approve removal of its separate task. Cancelling that approval stops removal before the package changes.
5. Check that the Windows taskbar and Alt+Tab are back. Setup retains backups, saved installers, separately installed certificates and provider permissions. It leaves Codex and chats alone. Direct removal through Windows Installed apps can discard packaged data and leave the separate close task and Codex hooks behind.

After you confirm installation or an update, Setup keeps the eight verified kit files in `%LOCALAPPDATA%\Glass.Updates\Glass-<version>`. In-app downloads also keep the release ZIP. A failed setup can leave a staged kit. Removing Glass preserves these kits and the private backups under `%LOCALAPPDATA%\Glass.Recovery` for rollback. Keep them private. Removing these folders manually removes their recovery options.

## Inspect and deploy

Use a standard user shell in the signed release folder. Confirm the controller's valid Authenticode signature, expected publisher and hash against the trusted record **before** running it. Ignore any untrusted instructions to bypass a policy. [Manage-Glass.ps1](Manage-Glass.ps1) requires the independent release record digest as `$releaseHash`. `Inspect` compares any existing registration to this exact release. For an update use `Install -WhatIf` with the previous release arguments instead.

```powershell
.\Manage-Glass.ps1 -Action Inspect -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash -WhatIf
```

The installation and rollback checks include Windows 11, a Microsoft-signed x64 `VCRUNTIME140.dll` and at least 256 MiB free on system, local data, package and temporary volumes. Use fixed local paths without links or wildcard characters. Keep Glass closed unless using `-Restart` for an update or `-CloseForRemoval` to request a verified, graceful exit during removal. The `-WhatIf` option skips closing Glass, backup, elevation, restore point creation and registration. It cannot confirm that System Protection will accept a new checkpoint.

For an authorised VM rehearsal, select **one** action per invocation. Supply the absolute directory and record digest of the older signed kit for an update.

```powershell
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Install -ReleaseHash $releaseHash -PreviousRelease $oldFolder -PreviousHash $oldHash
.\Manage-Glass.ps1 -Action Remove -ReleaseHash $releaseHash
.\Manage-Glass.ps1 -Action Remove -ReleaseHash $releaseHash -CloseForRemoval
.\Manage-Glass.ps1 -Action Remove -ReleaseHash $releaseHash -RemoveCodex -CodexHash $originalHelperHash
.\Manage-Glass.ps1 -Action Rollback -ReleaseHash $releaseHash -Snapshot $snapshotId -SnapshotHash $snapshotHash
```

The optional Codex removal needs the original CODEX_HOME and the independent SHA-256 recorded when registering the helper. It refuses modified registrations, ownership mismatches, changed binaries and linked paths. Run with `-WhatIf` for a preview. If removal of the helper fails after removing Glass, it can be retried with the same release. Recovery snapshots, personal signing keys and the development workspace remain intact. Direct Windows uninstall leaves the separate Codex registration in place.

For a first installation only, optionally add `-TrialSettings $path -TrialSettingsHash $settingsHash -TrialPhotosHash $photosHash` to the dry run and approved install. Supply the absolute trial `desktop-…\preferences\settings.json` path and independently recorded SHA-256 values. Omit the photo hash to skip the adjacent `news-photos.cache`. The controller checks the inputs, preserves the originals and imports copies after registration. It refuses to overwrite different files. The bounded photo cache and interrupted writes are preserved alongside settings in recovery snapshots. Only the complete validated cache can be restored automatically.

The controller checks the pinned package digest, Windows signature, publisher, manifest identity, target architecture and executable bytes. It rejects other registrations and refuses to force-close apps. Installation and updates use the current user's MSIX registration. Updates require a higher version and the signed previous package matching the installed executable. For command-line verification or rollback, keep an independent copy of the printed recovery ID and `Snapshot.json` digest. The saved `Snapshot.sha256` is a convenience copy in the same folder.

When requested on first install, [New-GlassRestorePoint.ps1](New-GlassRestorePoint.ps1) uses UAC to create or verify a checkpoint. An explicit rollback that reinstalls a package still requires a point. Routine updates, automatic in-place recovery and removal work independently of System Restore.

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
- Test denied approval, disabled protection, throttling, expired manual points and successful creation. Verify no registration on cancellation, explicit retry, continued installation without a checkpoint, and no option to ignore failures in signatures, backups or registration.
- Test enabling, declining and removing the close permission. Verify a normal thumbnail close, an eligible administrator window, a cancelled save prompt and rejection of a changed target. Check that updates retire the previous task, uninstall leaves no task for this account and other accounts are unaffected.
- Verify the loaded path, publisher, version, permission prompts, editable settings, ordinary exit, overlay exit and forced termination. Check Explorer, stock taskbars, Windows shortcuts and startup before and after.
- In the guest, check initial startup off, manual launch, duplicate launch, the exit chord, loss of either process, delayed displays and Explorer restart. After opting in, measure actual time from sign-in to both bars over several boots. Test disabling startup and uninstalling with a populated photo cache. Confirm Windows retains no Glass startup entry or package after removal.
- Interrupt backup, package update, rollback and settings recovery separately. Try corrupt or conflicting preferences. Confirm the original snapshot survives. Verify successful rollback by comparing both executable and saved data.
- Remove without opening Glass. Check package, shortcut and process absence, retained exports and second-user isolation. Reboot and repeat. Block release on unexplained changes or data loss.
