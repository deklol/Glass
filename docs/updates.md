# Updating Glass through GitHub

Each stable [Glass update](https://github.com/deklol/Glass/releases/latest) has one Windows x64 ZIP. Standalone and portable downloads use a separate private pre-release tagged `downloads-v<version>`. Never attach them to the stable release because installed updaters require exactly one asset. A source commit alone does not publish an update. You need access to the private repository.

## Settings → About

Installed Glass can check for stable releases from this private repository. The signed GitHub CLI must be in Program Files and signed in with read access. Glass uses the CLI's existing sign-in. No token field or background service is required. Portable previews only offer the browser link.

| Automatic updates | Behaviour |
| --- | --- |
| Notify (default) | Check two minutes after launch and then daily. Offer a newer version without downloading it. |
| Manual | Choose **Check now**, **Download**, then **Restart Glass** when ready. |
| Download | Check after two minutes and then once a day while running. Verify and stage a newer kit. Wait for **Restart Glass**. |
| Install when idle | Also request installation after five minutes without input. This can restart Glass. |

Glass keeps a saved update policy, including **Manual**. With **Show update notifications** enabled, a themed notice appears beside the bar when a new version is available. Glass waits while a game, full-screen client or panel is in the way. **Install and restart Glass** authorises the displayed version only. If Setup needs to review a permission, finish there. Closing the notice dismisses it for now.

**Do not disturb** turns off Glass update notices until you enable **Show update notifications** again in **Settings → About → Updates**. This does not change your update policy or Windows notification settings. Choose **Manual** to stop automatic checks.

The idle option waits while Glass detects a game, voice call, playing media, timer, open panel or pending close. It checks Windows inactivity again just before stopping Glass. The signed controller backs up the previous package and preferences, verifies the restart and attempts recovery if the update fails. A deliberate manual restart clears in-memory timers. Neither route reboots Windows.

Glass keeps downloaded kits under `%LOCALAPPDATA%\Glass.Updates\Glass-<version>`. On restart it checks the stable tag, digest, publisher, signed setup and installed version again. The matching previous kit must be in this cache, the command-line tool's default folder or an accessible release with that exact tag. Recovery receipts are in `%LOCALAPPDATA%\Glass.Recovery`. Keep the original kits and your independently recorded digests for rollback.

When the optional administrator close task is installed, Glass downloads and verifies the update, then shows **Open Setup** instead of restarting automatically. Selecting it checks the release, signature, cached files and recovery kit again before opening the signed update wizard. Keep Glass running to review your choices. Setup may ask for separate Windows approval to remove the old permission and register the new one. Background checks never open Setup or change permissions.

If the previous kit is unavailable or Windows keeps the updater inside the package being replaced, use the reviewed manual setup below. Background updates cannot change certificate trust or request elevation. A different signer requires a separate migration.

## Manual setup

1. In Glass, open **Settings → About → View updates**. Sign in to GitHub in your browser if needed. Compare the installed version in About with the latest stable release.
2. Setup automatically checks its saved copy of your installed version. Keep any older installer available in case the saved copy is missing.
3. For a newer version, choose `Glass-<version>-Windows-x64.zip` under **Assets**. Check the ZIP's SHA-256 against the publisher's independently supplied value. Extract it into a new folder on a local fixed drive. Keep the old kit separate.
4. Check **GlassSetup.exe → Properties → Digital Signatures** for the same trusted signer as the installed version. If a signature, version or checksum differs, stop. Never import a certificate from a download to get past a warning.
5. Open **GlassSetup.exe** or the independently verified standalone installer. Choose **Get started**, check your startup preference, then select **Review update → Update Glass**. A running Glass restarts and clears in-memory timers. Administrator window closing may need fresh approval because the helper's signed location changes. Choose services to connect or skip them, then select **Finish**.
6. If **Backup unavailable** appears, use **Locate original installer** when offered. For builds without a signed launcher, use an upgrade that includes the matching backup. See [setup, recovery and removal](../packaging/README.md).

### Optional command-line check

From a trusted copy of this source tree, use 64-bit **Windows PowerShell 5.1** with GitHub CLI already signed in to GitHub.com. Run as your normal user. Glass never needs a GitHub token in its settings.

```powershell
# Check the installed package and latest private release.
.\tools\Update-Glass.ps1

# Download and verify a newer kit, then print the path to GlassSetup.exe.
.\tools\Update-Glass.ps1 -Download
```

By default, the tool creates a fresh `Glass-<version>` folder under `%LOCALAPPDATA%`. To change the parent, add `-Destination` with the full path of an existing local folder. Allow 160 MiB free. The tool refuses linked paths, unexpected archive contents, existing destinations, equal or older versions, mismatched GitHub checksums and a change of signer. It checks the release tag against its commit, the signed launcher's release hash, the scripts, the signed MSIX contents and the account guide. It never starts setup or changes Windows trust. Continue from step 5.

## Publish a private build

Check the [release checklist](release-checklist.md) for the evidence still required before distribution.

Use the reviewed source commit on `main`. Publish only after testing the signed kit and the recovery path. Run commands from the root of a clean checkout with GitHub CLI signed in and permission to publish releases.

1. Build the release binaries, sign the package and [export the setup ZIP](../packaging/README.md#export-a-setup-zip). Keep the matching release binaries in `target\release`. Store the ZIP outside the source checkout.
2. Set `$archive` to the full ZIP path, `$zipSha256` to the trusted export result and `$certificateThumbprint` to the expected signing certificate thumbprint. Keep the signing key, staging directory and recovery records private.
3. Run the offline tests and review the planned publication. The `-WhatIf` check reads GitHub metadata and validates the ZIP in a temporary directory. It makes no remote changes.

```powershell
.\tools\Test-GlassUpdate.ps1 -Sample $archive -ExpectedSigner $certificateThumbprint
$publish = @{
    Publish = $archive
    ZipHash = $zipSha256
    Thumbprint = $certificateThumbprint
}
.\tools\Update-Glass.ps1 @publish -WhatIf
```

4. When authorised to publish the ZIP, run the command below.

```powershell
.\tools\Update-Glass.ps1 @publish
```

The publisher requires the private `deklol/Glass` repository. It checks the release version, local build hashes and guide, pins the draft to the commit on GitHub, uploads one asset and compares GitHub's reported size and SHA-256 with the reviewed ZIP. Only a matching upload can be published. The tag follows the package version, for example `v0.1.32` for MSIX `0.1.32.0`. The publisher verifies the tag and latest release after publication.

If the operation fails, inspect the Releases page before retrying. An interrupted upload can leave a draft. A failed final check can occur after publication. The tool never overwrites a release, deletes a draft or moves a tag. A new version is required for any correction to a published kit. Share the checksum and signer independently with intended recipients.

### Offline tests

`./tools/Test-GlassUpdate.ps1` uses synthetic release metadata and invalid ZIP fixtures. Add the signed sample arguments above for a local round trip with simulated GitHub responses. A prior-version ZIP tests refusal to publish against newer source. Use the matching current kit to test the complete draft and publish sequence. These tests never contact GitHub or install Glass. A live private release and a separate Windows upgrade rehearsal are still needed to verify delivery end to end.
