# Show local data in a custom pill

A local helper can show two short lines in Glass. For example, a build tool could show the latest result and how many tests passed. The helper writes a small file. Glass reads the text without starting the helper or giving it access to Glass commands.

## Try a reading

1. In the installed app, enable **Settings → Plugins → Local pill data**. The file location belongs to your Windows account and the installed Glass package.
2. Save the block below as `status.json`. Choose **Settings → Pills → Import pill**, select the file and give it a visible display.

```json
{
  "version": 1,
  "name": "Local status",
  "text": "{value}",
  "detail": "{detail}",
  "icon": "star",
  "width": 150,
  "open": "pills"
}
```

3. In **Settings → Pills**, choose **Customise** beside **Local status**. Select **Pair and copy path**. The copied location is specific to this pill and your Windows profile. Share it only with a trusted helper. Use **Copy path** to get the same location again. The pill shows a dash until it has a fresh reading.
4. Review [the optional PowerShell example](../examples/pill-feed.ps1). From the repository folder, run the command below in a normal PowerShell session. When asked for the path, paste the one from Glass without quotes.

```powershell
.\examples\pill-feed.ps1
```

5. Within a few seconds the pill should show the UTC time when the example ran. The example creates one file and exits. It refuses to overwrite existing files. After a minute the reading expires and the pill returns to a dash at the next check.

## Write a provider

Give your helper the copied path. It must publish one UTF-8 JSON object without a byte order mark, at most 1,024 bytes. This is the entire data format.

```json
{"value":"Build passed","detail":"24 checks"}
```

- `value` is required. Omit `detail` if you only need one line. Each line accepts up to 48 UTF-16 units. Some emoji count as two. Keep text on one line and avoid invisible formatting controls.
- Use `{value}` and `{detail}` in either line of the [pill template](pills.md). The helper's text is literal, so even `{cpu}` in a reading stays text. The template controls the icon, colour, width and click destination.
- Write a complete snapshot and close the file promptly. If the reader briefly holds it open, retry after a short delay. Refresh about every 20 seconds while the status is current. Writing faster than Glass checks only wastes work.
- Glass uses the file's last modification time. Future timestamps, readings at least 60 seconds old, invalid JSON, duplicate or extra keys and linked files are rejected. Missing or unusable readings show a dash.

## Control access

Set **Show on → None** to pause polling for one pill, or turn off **Plugins → Local pill data** to pause all paired pills. These settings keep the pairings. Choose **Unpair** to disconnect a pill. Removing or reimporting the pill also revokes its pairing. Use the new path after pairing again. Stop the helper separately to prevent further writes.

The snapshot is plain text in the package's local cache. Expiration and disconnection stop display, but the file may remain on disk. Glass Setup excludes this cache from recovery copies. Avoid secrets and personal details. Another program running as your Windows user can change the text. Never rely on a pill as proof of identity or permission to perform a sensitive operation.
