# One PDF from several files

```bash
md2pdf --merge intro.md install.md use.md -o guide.pdf
```

The files become the chapters of one document, in the order of the command line. Without
`--output`, the PDF has the name of the first one. `-`, the standard input, can be one of
them.

- [Settings and titles](#settings-and-titles)
- [Links between the files](#links-between-the-files)
- [Images and access](#images-and-access)
- [Messages](#messages)

## Settings and titles

The header of the first file counts for the whole PDF, with the `md2pdf.yaml` of its folder.
In the header of the other files, only `title` is read: it becomes the level 1 heading of a
chapter that has none. The other keys are ignored, with a warning.

Give a title to the document in the header of the first file:

```yaml
---
title: User guide
---
```

- With a `title`, the level 1 heading of each file is the one of its chapter. If the heading
  of the first file repeats the title, it is not shown twice.
- Without a `title`, the level 1 heading of the first file is the title of the document, as
  for a single file. This suits a first file that presents the others, such as a README.

Each file starts on a new page. To let them follow each other:

```yaml
merge:
  page-break: false
```

The numbers of the headings, figures, tables and footnotes go on from one file to the next.
The table of contents and the [lists of figures and tables](references.md) cover all of them.
A landscape section that is not closed ends with its file.

## Links between the files

The links that work on Git hosting work in the PDF:

| Markdown | Leads to |
|----------|----------|
| `[x](install.md)` | the start of this chapter |
| `[x](install.md#linux)` | its `Linux` heading, or its anchor of this name |
| `[](install.md#linux)` | the same, shown as a [reference](references.md) |
| `[x](#linux)` | the current file first, then the others in their order |

Two files can use the same headings, anchors and footnote names. A link to a file that is not
merged stays an ordinary link.

## Images and access

The images of a file are relative to its own folder. Each file reads its own folder and those
of `--allow`, but not the folders of the other files. What the settings of the first file name
(cover, logo, template) follows the [usual
rules](settings.md#files-that-a-document-can-read).

## Messages

Warnings and errors name the file and its line: `install.md:12: missing image: view.png`.
