# Troubleshooting

Find the message you see, or the symptom, below. If none fits, report it with
the [bug form](https://github.com/Ali2191/perceo/issues/new?template=bug.yml)
or, for one page, the
[page form](https://github.com/Ali2191/perceo/issues/new?template=bad-page.yml).

## Installing

### `the checksum does not match (expected ..., got ...); nothing was installed`

The downloaded archive is not the one the release lists in `SHA256SUMS`. The
script stopped before installing anything. The usual cause is a download cut
short or changed on the way (a proxy, a captive portal). Run the install line
again. If it fails the same way twice, do not work around it: report it with
the bug form and the two hashes from the message.

To check a release by hand, download its files into an empty folder and
compare:

```sh
curl -fLO https://github.com/Ali2191/perceo/releases/download/v0.1.0-alpha.4/SHA256SUMS
curl -fLO https://github.com/Ali2191/perceo/releases/download/v0.1.0-alpha.4/perceo-v0.1.0-alpha.4-aarch64-apple-darwin.tar.gz
shasum -a 256 -c SHA256SUMS --ignore-missing
```

On Linux, download `perceo-v0.1.0-alpha.4-x86_64-unknown-linux-gnu.tar.gz`
instead of the macOS archive.

On Linux, use `sha256sum -c SHA256SUMS --ignore-missing`. The archive should
print `OK`. The checksum shows that the download is intact. The binaries are
not signed, so it does not show who built them.

### `cannot download ... of v0.1.0-alpha.4 ...`

The script could not fetch the release's files from GitHub. Check your network
(`curl -I https://github.com`) and run the install line again. The message
also mentions a private repository and the GitHub CLI: that part is left over
from before the repository was public, and needs neither.

### `there is no binary for ... yet`

There are builds only for macOS on Apple Silicon and Linux on x86-64. On other
machines, build from source (see the [README](../README.md#build-from-source)).

### `the binary does not run on this system`

macOS 11 or newer, or Linux with glibc 2.35 or newer (Ubuntu 22.04, Debian 12,
Fedora 36), is needed. Nothing was installed.

### `perceo: command not found`

`~/.local/bin` is not on your `PATH`. Run it as `~/.local/bin/perceo`, or add
that folder to `PATH`. Client configurations use the full path, so they work
either way.

## Connecting

### Claude Code does not list Perceo, or shows it as failed

```sh
claude mcp get perceo
```

It should say `Status: ✔ Connected`. If not:

- Check that the path in `Command:` exists: `ls -l ~/.local/bin/perceo`.
- Check that the binary runs: `~/.local/bin/perceo --version`.
- Check that it answers as an MCP server (below).
- Start a new Claude Code session after adding it.

### Claude Desktop or Cursor does not show the tools

- Use the full path (`/Users/you/.local/bin/perceo`). Do not rely on `~` or
  `$HOME` being expanded inside the JSON file.
- The file must stay valid JSON: one outer pair of braces, commas between
  entries, no comma after the last one.
- Quit the app fully and open it again after editing.
- Claude Desktop keeps its logs in `~/Library/Logs/Claude/`; the MCP ones have
  `mcp` in their names.

### Check the server by hand

```sh
echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"1"}}}' | ~/.local/bin/perceo mcp
```

A working server prints one line of JSON with
`"serverInfo":{"name":"perceo","version":"0.1.0-alpha.4"}` and exits. If this
works and your client still fails, the problem is in the client's
configuration.

## Loading pages

### `cannot load ...: connect timed out after 10 s`

No connection to the site within 10 seconds. Since 0.1.0-alpha.4, Perceo tries
a site's addresses in parallel and opens fresh connections while it waits, so
one silent address no longer costs the whole load. If it still happens, the
site or your network is not answering. Check with `curl -I <the address>`; if
curl gets through and Perceo does not, report it with the bug form.

### `cannot load ...: request timed out after 30 s`

The whole load took longer than 30 seconds. A slow site, or a large page. Add
`--timeout 60` after `mcp` in the configuration to wait longer.

### `cannot load ...: cannot resolve ...: DNS error`

The site's name did not resolve. Check the address for typos.

### `... is on a private network; refused (allow it explicitly for local targets)`

Perceo refuses private, loopback and link-local addresses (`192.168.x.x`,
`10.x.x.x`, `localhost`) so that a page cannot make it reach your router or
local services. To read a server on your own machine on purpose, add
`--allow-private-network` after `mcp`.

### A site refuses Perceo, or answers differently than in a browser

By default Perceo tells sites what it is (`perceo/0.1.0-alpha.4`). Some sites
refuse that. Add `--user-agent chrome` after `mcp` to send Chrome's
identification and headers instead. That does not pass robot checks.

## A robot check answer

```text
page p2 · blocked by a robot check · HTTP 403
robot check: stackoverflow.com answered with a robot check (Cloudflare) instead of the page. Seen: title "Just a moment..."; HTTP 403; a challenge script (cdn-cgi/challenge-platform).
Nothing from the page was read. Perceo does not solve robot checks: try again later, or use another source.
tokens 83 (cl100k)
```

The site sent a check that a person is asking, instead of the page. Perceo
recognised it, read nothing, and did not run the check's scripts. It never
tries to pass one. What you can do:

- Try again later. Some sites send checks only now and then.
- Use another source for the same information, such as the site's API or
  another page.
- If you think it is an ordinary page wrongly taken for a check (it happens
  with short pages that quote a challenge's words), report it with the page
  form and choose "A robot check was not recognised, or an ordinary page was
  taken for one".

Some checks are not recognised and come back as a short, odd page instead. On
21 Dec 2026, pypi.org's "Client Challenge" page was one. Those are worth
reporting too.

## An `empty:` line

```text
page p3 · read with scripts (1 words; 100% of the 1 static words kept)
empty: no readable text; its scripts stopped with 4 uncaught errors, likely something Perceo's engine lacks
```

The page had no readable words, and the line gives Perceo's reading of why. What to do, by reason:

| The line says | What to do |
|---|---|
| `the server answered HTTP ...` | The site refused or failed. Check the address; try `--user-agent chrome`; try later |
| `it was sent to a sign-in or consent page` | The content needs a login or a cookie answer. Perceo has not been tested with real accounts; use another source |
| `it was redirected to ...` | Open the address it names, if that is what you wanted |
| `scripts are off for this page` | The page was opened with `javascript: never`. Open it again without that |
| `which have not been run` | Ask `find` a question, or open the page with `javascript: always` |
| `its scripts stopped with ... uncaught errors` | The page needs browser features Perceo does not have yet. Use another source, and report the page if it matters to you |
| `its scripts had not finished when the time limit ended them` | The page's scripts took longer than 8 seconds. Try once more; some pages are slow only at times |
| `its scripts ran and added no text` | It may need a login, a consent, or a missing browser feature |

"1 words" on the top line of an empty page is not a mistake in the page: the
count includes Perceo's own level marker line.

## Answers that look wrong

### `find` returns lines that do not answer, or misses an answer

`find` matches words. If the page says it another way ("1.55.0" for "latest
version"), it can miss. Try:

- reading the map from `open` before asking: region names often answer, such as
  `nav "tokio 1.55.0"`;
- other words, the ones the page would use;
- `find` inside one region with `region`;
- `snapshot` with `level: 2` and `region` to read that region in full.

### `find` returns about 1,000 tokens of similar rows

On pages of many similar rows (a news front page, a product list), a word can
match every row equally, and `find` fills its budget. Use `snapshot` level 2,
which keeps the rows in order, or lower `budget`.

### `no element has the reference "..." on this page`

The element changed or is gone (references follow what an element is, so a
changed text gives a new one), or the reference came from another page. Take a
new `snapshot` with `level: 1` and use a reference from it.

### `no page is open: call open with a URL first`

The page was closed, or the server restarted (pages do not survive a restart).
Call `open` again. At most 4 pages stay open; opening a fifth closes one and
says so.

### A click or a key did nothing

Hover, drag and key combinations are not supported. Some menus only open on
hover. If an ordinary button or link does nothing, report it with the page
form, with the reference and the answer you got.

### Text you can see in a browser is missing

- It may be drawn on a canvas, in an image, or in a PDF: Perceo does not read
  those.
- It may be added by scripts that Perceo did not run because other lines
  matched. Open the page with `javascript: always`. Perceo still keeps the
  reading without scripts if the one with scripts lost text.
- It may be counted as hidden by mistake. Look at the trust line, and read it
  with `snapshot` and `hidden: true`. If text a person sees is listed as
  hidden, report it.
