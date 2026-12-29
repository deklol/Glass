# Make a Glass pill

For live text from an external app, see [Pair a local data file](plugin-feed.md).

A custom pill is a small JSON file. You can give it one or two lines of text, a tinted icon and a panel to open when you click. It shares Glass’s animation, theme, spacing and display controls. You can import up to eight.

## Start with a working example

1. Open **Settings → Pills → Copy template**. Paste into a plain text editor. You can also use [the example file](../examples/pill.json).
2. Change **name** to identify your pill. Keep the braces around any live readings. Save as UTF-8 with the `.json` extension.
3. Choose **Settings → Pills → Import pill** and select the file. Click the new pill to try its panel. In the example, the panel shows network activity.
4. To update a pill, edit the original file and import it again under the same name. Use a different name to add another pill. Glass stores a copy of the definition in your settings and leaves the original file alone.
5. Choose **None** for its display to hide it. Use **Remove** to delete it from Glass.

```json
{
  "version": 1,
  "name": "Network speeds",
  "icon": "network",
  "text": "Down {down}",
  "detail": "Up {up}",
  "width": 126,
  "open": "network"
}
```

## Build your own

Only `version`, `name` and `text` are required. A single line of plain text also works. This two-line example opens Hardware monitor.

```json
{
  "version": 1,
  "name": "System load",
  "text": "CPU {cpu}",
  "detail": "RAM {memory}",
  "icon": "cpu",
  "colour": "#80DBCA",
  "width": 100,
  "open": "hardware"
}
```

| Field | What to enter |
| --- | --- |
| `version` | The number `1`. |
| `name` | A unique name up to 24 characters. Remove any spaces at the beginning or end. |
| `text` | Main line, up to 48 characters. |
| `detail` | Optional second line, up to 48 characters. |
| `icon` | `network`, `clock`, `calendar`, `cpu`, `memory`, `disk`, `star`, `apps` or `settings`. Omit for text only. |
| `colour` | Icon tint in `#RRGGBB`. Omit to follow the theme accent. Glass may adjust the displayed shade for contrast. |
| `width` | Whole number from 64 to 280, default 116. This is the content width including any icon, before padding and display scaling. Increase it if a label is cut off. |
| `open` | `home` (default), `quick`, `start`, `pills`, `hardware`, `cpu`, `memory`, `disk` or `network`. The last four open the relevant meter panel. |

## Live readings

Use up to four placeholders in each line. Field names and placeholders are case-sensitive. A dash means Glass has no reading yet. The width stays steady as values change.

| Placeholder | Display |
| --- | --- |
| `{cpu}` | Processor use in percent |
| `{memory}` | Physical memory used in percent |
| `{diskFree}` | Free space on the Windows volume in GB |
| `{down}`, `{up}` | Receive and send rates in KB/s or MB/s |
| `{time}` | Local time in your chosen Glass clock format |
| `{date}` | Local date in day/month/year order |
| `{windows}` | Number of windows in Glass’s current window list |

Glass uses the existing sampler. A visible pill requests only the readings its text needs. Hiding it lets the sampler drop those readings if nothing else uses them.

## File rules and privacy

Save one JSON object per file, up to 4,096 bytes. Use double quotes and no comments or trailing commas. Limits count UTF-16 units, so some symbols count as two. Keep each line on a single line and reserve braces for the supported placeholders. Unknown fields, unsupported icons and unrecognised panels are rejected.

The format supports local displays and built-in panels only. A definition cannot execute scripts, launch external commands, fetch URLs or read credentials, messages, clipboard contents or arbitrary files. Plain text is visible on your desktop and stored with your settings. Keep sensitive details out of it.
