# Updating Glass through GitHub

Each private [Glass release](https://github.com/deklol/Glass/releases) has one Windows x64 ZIP. A source commit alone does not publish an update. You need access to the private repository.

## Update Glass

1. In Glass, open **Settings → About → View updates**. Sign in to GitHub in your browser if needed. Compare the installed version in About with the latest stable release.
2. Keep the extracted setup kit for your **currently installed version**. Setup needs its `Release.json` and matching files to prepare recovery. If you've lost them, retrieve the same original version before proceeding.
3. For a newer version, choose `Glass-<version>-Windows-x64.zip` under **Assets**. Check the ZIP's SHA-256 against the publisher's independently supplied value. Extract it into a new folder on a local fixed drive. Keep the old kit separate.
4. Check **GlassSetup.exe → Properties → Digital Signatures** for the same trusted signer as the installed version. If a signature, version or checksum differs, stop. Never import a certificate from a download to get past a warning.
5. When ready, open **GlassSetup.exe**. Select **Choose previous kit**, pick the previous `Release.json` and choose **Review update**. The reviewed update can restart Glass and clear in-memory timers. Administrator window closing may need fresh approval because the helper's signed location changes.
6. Keep the new kit and your private recovery receipt. See [setup, recovery and removal](../packaging/README.md) for details.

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

The publisher requires the private `deklol/Glass` repository. It checks the release version, local build hashes and guide, pins the draft to the commit on GitHub, uploads one asset and compares GitHub's reported size and SHA-256 with the reviewed ZIP. Only a matching upload can be published. The tag follows the package version, for example `v0.1.31` for MSIX `0.1.31.0`. The publisher verifies the tag and latest release after publication.

If the operation fails, inspect the Releases page before retrying. An interrupted upload can leave a draft. A failed final check can occur after publication. The tool never overwrites a release, deletes a draft or moves a tag. A new version is required for any correction to a published kit. Share the checksum and signer independently with intended recipients.

### Offline tests

`./tools/Test-GlassUpdate.ps1` uses synthetic release metadata and invalid ZIP fixtures. Add the signed sample arguments above for a local round trip with simulated GitHub responses. A prior-version ZIP tests refusal to publish against newer source. Use the matching current kit to test the complete draft and publish sequence. These tests never contact GitHub or install Glass. A live private release and a separate Windows upgrade rehearsal are still needed to verify delivery end to end.
