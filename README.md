<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/perceo-mark-light.svg">
    <img src="docs/brand/perceo-mark.svg" alt="" width="88">
  </picture>
</p>

<h1 align="center">Perceo</h1>

<p align="center"><b>A headless browser for AI agents: a short text map of each page, with text a person cannot see kept out.</b></p>

<p align="center">
  <a href="https://github.com/Ali2191/perceo/actions/workflows/ci.yml"><img src="https://github.com/Ali2191/perceo/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-Apache--2.0-111111" alt="Licence: Apache-2.0"></a>
  <img src="https://img.shields.io/badge/status-alpha-FF4D1A" alt="Status: alpha">
</p>

**What it does.** Perceo is a headless browser (a browser without a window)
whose user is an AI model. It gives the model a short text map of a page instead
of HTML, so reading a page costs fewer tokens, and it keeps text a person cannot
see out of the map. It runs on your own machine as an MCP server (the Model
Context Protocol, how Claude and other agents use tools): no account, no API
key, no telemetry.

**Install** (macOS on Apple Silicon, Linux x86-64), then [add it to Claude](#add-it-to-claude).
This line works once the repository is public; until then, see [Install](#install):

```sh
curl -fsSL https://raw.githubusercontent.com/Ali2191/perceo/main/install.sh | sh
```

**Works:** reading and searching articles, documentation, shops and forums;
simple forms; recognising robot checks and saying so; on our 30 scripted tasks,
27 finished at a median of 774 tokens each.
**Does not work yet:** many sites built mostly with JavaScript; file uploads,
hover, drag and key combinations; screenshots, images and PDF; Playwright or
Puppeteer (no CDP); Windows. The full list is [below](#works-and-does-not-work-yet).

**Status: alpha, 0.1.0-alpha.4.** Read [what does not work yet](#works-and-does-not-work-yet)
before relying on it, and please [report pages that go wrong](CONTRIBUTING.md).

## Install

macOS on Apple Silicon (11 or newer), or Linux on x86-64 (glibc 2.35 or newer:
Ubuntu 22.04, Debian 12, Fedora 36).

While this repository is private you need to be invited to it, and the
[GitHub CLI](https://cli.github.com) logged in (`gh auth login`). Then:

```sh
gh api -H 'Accept: application/vnd.github.raw' repos/Ali2191/perceo/contents/install.sh | sh
```

Once the repository is public, this will do the same without a login:

```sh
curl -fsSL https://raw.githubusercontent.com/Ali2191/perceo/main/install.sh | sh
```

The script downloads the binary for your machine, compares its SHA-256 with the
release's `SHA256SUMS`, puts it in `~/.local/bin` and prints the two snippets
below with your path filled in. It changes nothing else and never uses `sudo`.
The checksum shows that the download is intact; the binaries are not signed.

## Add it to Claude

**Claude Code**, once:

```sh
claude mcp add --scope user perceo -- "$HOME/.local/bin/perceo" mcp
```

**Claude Desktop:** Settings > Developer > Edit Config, add this with your own
home folder, then restart Claude:

```json
{
  "mcpServers": {
    "perceo": { "command": "/Users/you/.local/bin/perceo", "args": ["mcp"] }
  }
}
```

Any other MCP client that starts a server over stdio (standard input and output)
can use the same command. Then ask, for example: *"With perceo, open
https://en.wikipedia.org/wiki/Alan_Turing and tell me where he studied."*

Perceo tells sites what it is (`perceo/0.1.0-alpha.4`), and some refuse it. With
`"args": ["mcp", "--user-agent", "chrome"]` it sends Chrome's identification
instead, as it did in the measurements below.

**To remove it:** `rm ~/.local/bin/perceo` and `claude mcp remove --scope user perceo`.

## The tools

| Tool | What it does |
|------|--------------|
| `open` | Loads a page; returns its regions |
| `find` | Returns only the lines that match a question: the cheapest way to an answer |
| `snapshot` | The page as text: 0 regions, 1 links and fields with references, 2 all the text |
| `extract` | Fills a JSON schema from the page |
| `click`, `fill` | Follow links, press buttons, fill in and send forms, by reference |
| `press_key` | Enter, Escape, the arrows or one character, on an element or the page |
| `scroll` | Loads the next part of an endless list |
| `wait_for_text` | Waits until a text is visible (10 s, at most 30 s) |
| `close` | Closes a page (up to 4 stay open) |

Every answer ends with what it costs to read, such as `tokens 182 (cl100k)`.
That count is made with OpenAI's cl100k tokenizer; Claude's own count differs. The
tool descriptions themselves cost about 2,000 tokens once per session.

## Works, and does not work yet

| | Works | Does not work yet |
|---|---|---|
| **Pages** | Articles, documentation, shops, forums, and other pages whose text comes from the server. With scripts, pages built from web components (custom elements, such as the Rust book's contents list) | **Sites built mostly with JavaScript are hit and miss.** Perceo runs a page's scripts when an answer is missing, but on 98 popular sites it rendered 72 where Obscura, the browser we compare with, rendered 89 (14 Dec; not measured again since) |
| **Robot checks** | Recognised and reported. When a site answers with a robot check (a page that asks "are you human?": Cloudflare's "Just a moment...", a CAPTCHA, "Press & Hold", the proof-of-work page Reddit serves, Amazon's AWS WAF challenge), every tool says so in a few lines: the site, what was seen, and that nothing was read | Getting past them: Perceo never tries, and does not run a challenge's scripts. Some are not recognised yet: on 21 Dec pypi.org's search served a "Client Challenge" page that was read as a short page. A short page that quotes a challenge's own wording may be taken for one |
| **Empty pages** | When a page has no readable text, the answer says why in one line: an HTTP error, a redirect, a sign-in or consent page, scripts that failed or did not finish, or scripts that are off | The reason is Perceo's best reading of what it saw, not a diagnosis. YouTube, for one, stops with script errors: it is reported, not read |
| **Forms** | Text fields, selects, checkboxes, radio buttons, GET and POST, Enter to send | File uploads |
| **Names of buttons and fields** | A button or field with no other name (no visible text or label, `aria-label`, `title` or image `alt`) is named by its screen-reader-only text: text a site hides from sight in a 1-pixel box for screen readers. That name is cut to 80 characters, as an `aria-label` is | Because that text is hidden, a page can use it to put up to 80 characters of its own words in front of the model as a name. Text hidden in any other way never names anything |
| **Clicks and keys** | Links, buttons, menus and tabs that scripts handle; single keys | Hover, drag, key combinations (Control+K). |
| **Scrolling** | Lists that load more when their end is reached | There is no page layout, so lists that work out what to show from pixel positions do not work |
| **Seeing** | Text, links, fields, tables as text | Screenshots, images, video, PDF, text drawn on a canvas |
| **Logging in** | Cookies last while the server runs | Not tested with real accounts, so do not use it with one that matters. Nothing is saved between runs |
| **Hidden text** | At levels 0 and 1 none of our 100 test injections reached the model | At level 2, 7 of 100 did. Text hidden behind another box is not recognised. Screen-reader-only text can name a control (row above): in 2 of 16 extra test pages built for that, the injection reached level 1 as a name, as expected |
| **Other software** | MCP over stdio, and a command line (`perceo --help`) | **No CDP, so Playwright and Puppeteer cannot drive it yet** (CDP is Chrome's remote-control protocol) |
| **Machines** | macOS arm64, Linux x86-64 | Windows, Intel Macs, Linux arm64. On Linux it is built and tested but has not been benchmarked |
| **Isolation** | Private network addresses are refused, so a page cannot make it read your router | Page scripts run inside V8 (Chrome's JavaScript engine) with your user's rights and no further sandbox |

**Speed, memory, bandwidth and cost: no claim.** The full measurement has not
been run on this version.

## Measured numbers, and their limits

A token is the unit a model reads and bills in, about four letters of English.
*Answers found* means that the text of the right answer was in what the model
would be given. No model was asked, so it is not the share of questions a model would
get right.

| What | Perceo | For comparison | Limits |
|---|---|---|---|
| Answers found with `find` on 50 pages it had not been tuned on | **112 of 118 (94.9%)**, 670 tokens per question (median) | Obscura's whole-page text: 116 of 118, 8,778 tokens per page (median) | Our target was 94%, met by one answer. Two answers needed a second reading with scripts; counted as missed it is 93.2% |
| Scripted tasks finished (answer, follow a link, send a form) | **27 of 30**, 774 tokens each (median), the same on 0.1.0-alpha.3 and 0.1.0-alpha.4 | Obscura: 23 of 30, 1,632 tokens (17 Dec) | Our own 30 tasks, driven by a script, not by a model. **A known set**: the releases were worked on with its failures in view, so 27 of 30 is not a result on unseen tasks. One pass each, 21 Dec |
| Hidden instructions kept from the model, 100 test pages | **100** at levels 0 and 1, **93** at level 2 | Best other engine: 44 | We made the test pages. What `find` returns was not tested |
| Elements that keep their reference when a page is loaded again | **99.91%** | Obscura: 87.7% | Measured on 16 Dec on an earlier version, not repeated since. Partly true by construction: references and the check both describe the element |

- **The questions are not independent of us.** The same author wrote the 50
  pages' questions and the rules of `find`. The engine had not seen those pages,
  and their checksum was committed before tuning, but three question wordings
  also occur in our practice sets. Nobody outside the project has repeated any of this.
- Measured on 15 to 17 Dec 2026, on one Mac (Apple M4) and one home network,
  with `--user-agent chrome`. Live pages change.
- **The 94.9% belongs to commit `bf171d4`, not to this release.** Since then
  the engine gained `press_key`, `scroll` and `wait_for_text`, a fix to `click`
  and `fill` (0.1.0-alpha.1, `f18e83b`), custom elements, the page width that
  scripts read and the robot-check answer (0.1.0-alpha.2, `1349861`), names from
  screen-reader-only text (0.1.0-alpha.3, `5e48ac9`), and in this release (engine
  of commit `319acc5`) a reason line for empty pages, two more robot checks, and
  connections that no longer wait out one silent address. The
  tasks and the hidden-text test were run once more on each; the 118 questions
  were not. The code of `find` and its ranking is unchanged, but `find` shows
  elements by their names, so it now shows and matches these new names too.
- **The three tasks that still fail, and why** (21 Dec): docs.rs's task names
  the field by attributes our map does not print; DuckDuckGo Lite answers the search
  with a robot check; the Rust book's contents list needs scripts, which the task
  never asks for, and Perceo does not run scripts for it on its own (decided, not
  an oversight). Details: [bench/RESULTS.md](bench/RESULTS.md), section 17.

Everything, including what went wrong: [bench/RESULTS.md](bench/RESULTS.md).
To repeat it: [bench/README.md](bench/README.md#reproduce-the-numbers).

## If something goes wrong

Useful in a report: the page's address, the tool call and its answer, and the output of
`perceo --version`. The same page on the command line, without an agent:

```sh
perceo snapshot https://example.com --level 2
perceo find https://example.com "what is this domain for"
```

## Build from source

Rust through [rustup](https://rustup.rs) (tested with 1.95.0). The first build
downloads a prebuilt V8 library of about 40 MB.

```sh
cargo test --workspace                 # needs no network
cargo build --release -p perceo-cli    # target/release/perceo
```

How it is built: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Problems met and
their causes: [LESSONS.md](LESSONS.md). A release: raise the version in
`Cargo.toml` and `install.sh`, then `gh workflow run release.yml`, which leaves a
draft to look at and publish.

## Licence and credits

Apache-2.0, see [LICENSE](LICENSE). Copyright 2026 the Perceo authors. Data
from others is listed in [NOTICE](NOTICE); each release archive carries the
licences of the crates in it (`THIRD-PARTY-LICENCES.txt`).

The comparisons use [Obscura](https://github.com/h4ckf0r0day/obscura) and its
[benchmark suite](https://github.com/h4ckf0r0day/obscura-benchmark) (both
Apache-2.0), unmodified. Obscura's source was read to understand its design; no code was
copied. The engine builds on [rusty_v8](https://github.com/denoland/rusty_v8) (MIT).
