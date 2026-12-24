# Convert at each change: `--watch`

```bash
md2pdf report.md --watch
```

The PDF is written, then written again each time a file of the document changes,
until Ctrl+C:

```
report.pdf written (0.4 s)
watching report.md (Ctrl+C to stop)
report.pdf written (0.2 s)
```

All the other options work as usual: `--template`, `--output folder/`, `--strict`...
With several files, only those concerned by the change are converted again.
`--dry-run`, and `-` for the standard input or output, cannot be used with it.

## What is watched

- the Markdown files;
- the images and the files that they use, even those that are missing for now;
- the settings: header of the document, `md2pdf.yaml` of its folder, of the parent
  folders and of the storage folder, even if they appear later;
- the template folder, without its hidden files, and the file of `--style`;
- the pages (`cover`, `last-page`...) and the Typst files that they include.

A new file that a pattern such as `docs/*.md` would match is not added: start the
command again.

## Good to know

- An error does not stop the watching: the message is shown, and the last good PDF
  stays.
- The new PDF takes the place of the old one in one step, so a reader never opens half
  a file. On Windows, some readers lock the PDF that they show: a message tells it,
  and the next change tries again.
- Only what has changed is laid out again, so the next conversions are much faster
  than the first one. The layout of the last document stays in memory for this. With
  several files, a change in another file takes as long as a first conversion.
- The size and the date of the files are compared about four times per second, less
  often when the disk is slow. This also works on network folders, in containers and in
  WSL.
- A [remote image](remote-images.md) is downloaded once. To get a new version of
  it, start the command again.
