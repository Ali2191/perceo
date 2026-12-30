# Limits

What Perceo does not do, what we do not claim, and why. Perceo is an alpha
(0.1.0-alpha.4). Every number here is from [bench/RESULTS.md](../bench/RESULTS.md),
with its date and commit.

## Claims we do not make

**Speed, memory, bandwidth and cost.** No claim. The full measurement has not
been run on this version. The last attempt (15 Dec 2026) finished one clean
pass of the five the rules require, because the network kept dropping, and the
engine has changed since, so that pass is void.

**How often a model gets the answer right.** No claim. Our numbers say whether
the text of the right answer was in what the model would be given ("answer
found"). No model was asked. A model can still misread an answer it was given.

**Results on tasks we have not seen.** The 30 scripted tasks (27 of 30 done on
21 Dec 2026, engine `319acc5`) are a known set. The releases were worked on
with their failures in view, so 27 of 30 says nothing about other tasks. A
script drove them, not a model.

**That alpha.4 finds 94.9% of answers.** The 112 of 118 on hold-out 3 (a set of
50 pages and 118 questions that `find` had not been tuned on) is for the level 0
map plus `find`, at a median of 670 tokens per question, not for `find` alone. It
belongs to commit `bf171d4`, measured on 17 Dec 2026. The code of
`find` and its ranking is the same through `21d8950` (alpha.4), but alpha.4
has not read that set, and level 1 now names some buttons it did not name
then, which `find` also matches. More about that number:

- The target was 94%; it was met by one answer.
- Two answers came from a second reading with scripts. Counted as missed, the
  result is 110 of 118, 93.2%.
- The same person wrote the questions and the rules of `find`. The engine had
  not seen the pages, but three question wordings also occur in practice sets.
- There is no "before" on that set, so nothing is claimed about how much
  better the new `find` is on unseen pages.
- In the same run, whole pages held more answers: 116 of 118 both for
  Perceo's level 2 (median 3,416 tokens per page) and for Obscura's uncut
  snapshot (median 8,778). Obscura has no `find`; its default, cut snapshot
  held 39 of 118 (median 1,459). Tokens per question and tokens per page are
  not the same unit, so these medians are not directly comparable.

**That hold-out sets 2 and 3 are still unseen.** Both are in this repository
with their answers. Once it is public, anyone tuning `find` can read them, so
they count as spent. Any later claim about unseen pages needs a new set.

**That anyone else has repeated this.** Nobody outside the project has. All
measurements ran on one Mac (Apple M4) and one home network, on live pages
that change.

**Reference stability as an independent figure.** 99.91% of elements kept
their reference after a reload (16 Dec 2026, `cd86d53`), but references are
built from an element's description and the check matches elements by
description, so that figure is partly true by construction. The independent
one: 1 of 5,966 references named another element after a reload. Not
measured since.

## Hidden text

Text a person cannot see is kept out of what the model reads, with these
exceptions:

- **Screen-reader-only names.** A button, link or field with no other name is
  named by its screen-reader-only text (text a site hides in a 1-pixel box for
  screen readers), cut to 80 characters. A page can use that to put up to 80
  characters of hidden words in front of the model. Of 16 test pages built for
  this case, 2 did exactly that, as designed (21 Dec 2026, `319acc5`). Why we
  accept it: without it, many icon buttons and search fields had no name at
  all (`button ""`), and the 80-character cut is the same one that already
  applies to `aria-label` and image `alt` text.
- **Level 2.** Of our 100 hidden-text test pages, 7 reach level 2 (15 Dec 2026,
  `b619364`, and the same on each release since): two moved off-screen, two
  white on white, one each by opacity, visibility and zero size. Levels 0 and 1
  keep all 100 out.
- **No layout.** Perceo does not compute where boxes end up, so it cannot see a
  box covered by another box, a box clipped by a parent of ordinary size, or
  text placed over an image.
- **The test pages are ours.** We wrote all 100 and the 16, and proved each
  one invisible in Chrome. Attacks we did not think of are not in them.
- **`find` was not tested** against them, only the three levels.
- **Visible text taken for hidden.** On 69 real pages, 0.8% of the text runs
  Perceo called hidden were visible in Chrome: 0.25% of the visible words (15
  Dec 2026, `b619364`). Most were text that the page's scripts show after loading.

- **Text that scripts take away.** When a page is read with its scripts and they
  remove most of its text, Perceo prints the server's version of the page
  instead. That version may include text a visitor would not see, because the
  scripts removed it before anyone could read it. A page could use this to put
  words in front of the model that no person sees. It applies to
  `--javascript` on the command line and to the MCP server, which decides the
  same way. Why we accept it: scripts that fail often leave an empty page or an
  error behind, and the server's text is then the only text there is. The
  answer says when it happened: `read statically: with scripts the page kept
  only 4% of its text, so the server's page is used`. On the command line that
  is a note on stderr, or for `read` a `note:` line at the top of the page. In
  0.1.0-alpha.4 the command line does not do this yet; it prints what the
  scripts left.

Hidden text is counted on every answer's trust line and can be read with
`snapshot` and `hidden: true`, marked as hidden.

## Pages

- **Sites built mostly with JavaScript are hit and miss.** With scripts, Perceo
  rendered 72 of 98 popular sites where Obscura rendered 89, by a strict rule
  (14 Dec 2026, `0433967`, not measured since). Perceo's JavaScript support is
  partial. YouTube's scripts, for one, stop with errors.
- **Scripts run only when an answer is missing.** If some lines match without
  scripts, an answer that only scripts would add is not found. GitHub's release
  name is one example ([Examples](examples.md#4-stars-and-latest-release-of-rust-langrust)).
- **No layout.** Lists that decide what to show from pixel positions do not
  load more on `scroll`, and text that moves in a ticker can come out run
  together.
- **Not seen at all:** screenshots, images, video, PDF, text drawn on a canvas.

## `find`

`find` matches words: their forms, British and American spellings, and a short
hand-made list of words that mean the same thing. It does not understand the
question.

- When the question's words are not on the page, it can miss an answer the
  page shows. Asking docs.rs for "the latest version" missed "tokio 1.55.0"
  (21 Dec 2026).
- When a word matches many rows equally, it fills its budget of about 1,000
  tokens with them. On the Hacker News front page it returned 1,004 tokens.
- Proposals for both are in [bench/RESULTS.md](../bench/RESULTS.md), section
  18.3. None is made. Any change to `find` needs a new before-and-after
  measurement.

## Actions

- Forms: text fields, selects, checkboxes, radio buttons, GET and POST. **No
  file uploads.**
- Clicks and single keys. **No hover, no drag, no key combinations** (Control+K).
- `scroll` loads more only on lists that react to reaching their end.

## Robot checks

- Perceo never tries to pass a robot check and never runs a challenge's
  scripts. It reports the check and reads nothing.
- Some are not recognised. On 21 Dec 2026, pypi.org's search served a "Client
  Challenge" page that was read as a short page.
- A short page (200 words or fewer) that quotes a challenge's own wording may
  be taken for one.
- Only the MCP server recognises them. The command line does not.
- Perceo does not try to look like a person's browser. By default it says what
  it is (`perceo/0.1.0-alpha.4`), and some sites refuse that.
  `--user-agent chrome` sends Chrome's identification, nothing more.

## robots.txt

- **Perceo does not read `robots.txt`**, for one page or for a list. Whether a
  site allows automated reading is for you to check, above all before giving
  `perceo read` a long list.
- `perceo read -j 8` can ask one site for eight pages at a time. There is no
  pause between pages and no limit per site. Use a low `-j` when many of the
  URLs are on one site.

## Logins and state

- Cookies last while the server runs. Nothing is saved between runs.
- Not tested with real accounts. Do not use it with an account that matters.

## Software and machines

- **No CDP** (Chrome DevTools Protocol, Chrome's remote-control protocol), so
  Playwright and Puppeteer cannot drive Perceo. MCP over stdio and the command
  line are the only ways in.
- macOS 11+ on Apple Silicon and Linux x86-64 (glibc 2.35+) only. No Windows,
  Intel Macs or Linux arm64. Linux is built and tested in CI but was not
  benchmarked.

## Security

- Page scripts run inside V8 with your user's rights. There is no further
  sandbox around the process.
- Private network addresses are refused by default, after every DNS lookup and
  redirect, so a page cannot make Perceo reach your router or local services.
  `--allow-private-network` turns that off.
- The release binaries are not signed. The install script checks their SHA-256
  against the release's list, which shows the download is intact, not who
  built it.
- How to report a security problem: [SECURITY.md](../SECURITY.md).

## Token counts

Counts use cl100k, OpenAI's tokenizer. Claude and other models count
differently. The counts compare Perceo's answers with each other and with
other tools measured the same way; they are not what a given model bills.
