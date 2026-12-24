# Remote images

```markdown
![Build](https://img.example.org/build.svg)
```

By default, such an image is not downloaded: the PDF shows its text in a frame,
and a warning tells it. A download tells the server that the document was
converted, when and from where: this is your choice, not the one of the document.

- [Accept them](#accept-them)
- [Rules](#rules)
- [Proxy and certificates](#proxy-and-certificates)

## Accept them

For one command:

```bash
md2pdf report.md --remote-images
```

For all your documents, in the `md2pdf.yaml` of the [storage
folder](settings.md#storage-folder):

```yaml
remote-images: true
```

or only from some servers:

```yaml
remote-images:
  - img.example.org
  - "*.example.com"      # all that is below example.com, but not example.com
```

A redirect must also lead to a server of the list. `--remote-images` accepts all
the servers, whatever the list. The key is ignored, with a warning, in the header
of a document and in the `md2pdf.yaml` of its folder.

## Rules

An image that breaks a rule is replaced by its text, with a warning that gives the
reason. The rest of the PDF is not affected.

- Only `https://` addresses, without a password. Redirects too, 5 at most.
- PNG, JPEG, GIF, WebP and SVG, recognized by their content. An SVG that shows
  other files or addresses, or that declares entities, is refused.
- At most 20 MB and 20 seconds for an image, 100 images, 100 MB and 60 seconds
  for a document.
- Only servers of the public Internet: a document cannot reach your computer or
  your local network.
- The request holds no cookie, no referrer and no name of a file. The program
  presents itself as `md2pdf`.
- Each address is downloaded once per run, and nothing is kept on the disk. With
  `--watch`, an address that failed is tried again after a minute, at the next change.

## Proxy and certificates

The proxy given by `ALL_PROXY`, `HTTPS_PROXY` or `HTTP_PROXY` is used, except for the
hosts of `NO_PROXY`. The proxy then finds the address of the servers itself. Private
addresses, local names (`localhost`, `printer`, `nas.local`) and names that your
computer knows as private are still refused, but only the rules of the proxy
protect a private server that your computer does not know.

On Linux and Windows, the certificates are checked with those of the system, which
include the ones added by a company. A Linux container needs its package of
certificates (`ca-certificates`). On macOS, the list of Mozilla, included in the
program, is used: the certificates added to the keychain are not known.
