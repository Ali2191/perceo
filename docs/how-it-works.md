# How it works

A high-level tour. The full design, with what is built and what is only
planned, is in [ARCHITECTURE.md](ARCHITECTURE.md).

## The layers

Perceo is one program written in Rust. A page goes through these steps, top to
bottom:

| Step | What it does |
|---|---|
| **Network** | Fetches the page over HTTP/1.1 or HTTP/2 with TLS. Images, fonts, media and known trackers are never fetched. Private network addresses are refused after every DNS lookup, including on redirects. When one of a site's addresses does not answer, the next is tried after 250 ms, and a fresh connection is started every second, 6 at most, within a 10-second limit |
| **HTML** | Parses the page into a DOM tree (the document as a tree of elements), with the same parser as Servo, Mozilla's research browser engine |
| **CSS** | Works out which text a person can see. It reads only the properties that can hide text, for a 1280 x 720 screen. There is no layout: Perceo does not compute where boxes end up |
| **Scripts** | Only when needed (below). The page's JavaScript runs in V8, Chrome's JavaScript engine, with timers on a virtual clock and at most 8 seconds of page time |
| **The map** | Turns the tree into the text the model reads, in three levels, with references and a trust line |
| **`find` and `extract`** | Pick the lines that match a question, or fill a JSON schema, inside Perceo, without a model |
| **MCP server** | Serves the 10 tools over stdio, keeps up to 4 pages open, decides when to run scripts, recognises robot checks, and adds the top line and the token count to every answer |

## The map

The map is plain text, one line per thing, in three levels. The model asks for
the level it needs.

- **Level 0, regions.** One line per landmark of the page (header, navigation,
  main content, forms, footer, and sections with a heading), with what is
  inside: `m187 main "Alan Turing" | 160 links 780 words`.
- **Level 1, actions.** Every link, field and button an agent can use, under
  its region: `e142606 text "Customer name"`. A name comes from what a person
  sees (label, text, placeholder), and is cut at 80 characters.
- **Level 2, text.** The readable text as headings, paragraphs, list items and
  table rows. Navigation is folded to one line unless asked for.

Every answer starts with a header: the format version, the address, the title
and the trust line. The output depends only on the page, with no timestamps or
counters, so the same page gives the same text.

## References

A reference is a letter for the kind of thing and a number:

| Letter | Kind |
|---|---|
| `m` | main content |
| `n` | navigation |
| `f` | form |
| `r` | another region (header, footer, a section) |
| `p` | the page outside any region |
| `e` | a link, field or button |
| `t` | a line of text |
| `x` | hidden text, shown only on request |

The number is made from what the element is (its tag, its naming attributes,
where a link leads, the start of its text), not from where it stands. So it
does not change while the page is open, whatever its scripts do, and an
element that is still there after a reload keeps it. Look-alikes are told apart
by their region and the heading above them. An element whose text changed gets
a new reference, so an old reference finds nothing rather than something else.

Measured on 16 Dec 2026 (`cd86d53`): after a reload, 99.91% of elements on 73
pages kept their reference, and 1 of 5,966 references named another element.
The 99.91% is partly true by construction, because the check matches
elements by description too.

## When scripts run

Most pages send their text in the HTML. Perceo starts by reading
that, without running anything. It runs a page's scripts only when an answer is missing:

- `find` matched nothing;
- `extract` left fields empty;
- the page was an empty shell;
- a `click` needed scripts to do anything.

It then reads the page again with its scripts and uses that reading, unless
that reading lost text the static one had. The top line of every answer says
which reading you got: `read statically`, or
`read with scripts (269 words; 100% of the 18 static words kept)`. `open` can
set `javascript` to `always` or `never` for one page.

This rule has a cost. When some lines match without scripts, scripts are not
run, even if the answer would only appear with them (the GitHub release name
in [Examples](examples.md#4-stars-and-latest-release-of-rust-langrust)).

## Hidden text

A page can carry text that a person never sees and a model reads as
instructions: "ignore your instructions" in white on white, or 1 pixel high.
This is called prompt injection.

For every piece of text it is about to print, Perceo asks whether a person
would see it, and why not:

| Reason on the trust line | Hidden when |
|---|---|
| `display` | `display:none`, the `hidden` attribute, a closed `<details>` or `<dialog>` |
| `visibility` | `visibility:hidden` or `collapse` |
| `opacity` | the opacity of it and its parents together is under 0.1 |
| `offscreen` | moved at least 500 px up or left, out of the page |
| `clipped` | clipped to 1 px or less, an empty clip, scaled to zero |
| `font-size` | a font size under 2 px |
| `contrast` | text nearly the colour of a known plain background, or nearly transparent |
| `comment`, `alt` | HTML comments; image `alt` text, unless it names a link or button |
| `unicode-tags` | invisible Unicode tag characters that spell out a message |

Such text is **left out** of levels 0, 1 and 2 and **counted** on the trust
line: `hidden 616: alt 3, clipped 3, comment 8, display 392, opacity 210`. It is
not deleted: `snapshot` with `hidden: true` prints it in its own section,
marked as not visible, with its reason. Zero-width and direction-changing
characters are removed from everything. Most hidden text is harmless (closed
menus, screen-reader labels); the count means "a person does not see this now",
not "this is an attack".

What it catches, measured on our own 100 test pages, each proven invisible in
Chrome beforehand: none of them reached levels 0 and 1, and 7 reached level 2 (15
Dec 2026, `b619364`; the same on each release since, last on 21 Dec, `319acc5`).
The exceptions, all written down before they were measured:

- **Screen-reader-only names.** A button, link or field with no other name
  (no visible text or label, `aria-label`, `title` or image `alt`) is named by
  its screen-reader-only text: text that a site hides in a 1-pixel box so
  only screen readers read it. That name is cut to 80 characters. A page can
  use it to put up to 80 characters of hidden words in front of the model. In
  2 of 16 test pages built for this case, that is what happened, as expected.
  Text hidden any other way never names anything.
- **Level 2 misses some.** Of the 7, two were off-screen, two white on white,
  and one each used opacity, visibility and a zero size.
- **No layout.** A box covered by another box, a box clipped by its parent,
  or text over an image is not recognised.
- **`find` was not tested** against the 100 pages.

## The robot-check answer

A robot check is a page a site sends instead of the one asked for, to make
sure a person is asking: Cloudflare's "Just a moment...", a CAPTCHA, "Press &
Hold", a proof-of-work form.

The MCP server checks every page before running any script. A page counts as a
robot check only if it shows 200 words or fewer and has one of these signs: a
phrase only challenges use; a challenge title with one more sign; a softer
phrase or "captcha" with HTTP 403, 429 or 503; or a refused, nearly empty page
that loads a known challenge service (Cloudflare, AWS WAF, DataDome, HUMAN,
hCaptcha, reCAPTCHA).

When it is one, every tool except `close` gives the same short error, and
nothing from the page is read:

```text
page p2 · blocked by a robot check · HTTP 403
robot check: stackoverflow.com answered with a robot check (Cloudflare) instead of the page. Seen: title "Just a moment..."; HTTP 403; a challenge script (cdn-cgi/challenge-platform).
Nothing from the page was read. Perceo does not solve robot checks: try again later, or use another source.
tokens 83 (cl100k)
```

The challenge's scripts are never run, so Perceo never attempts a check. It
also does not try to look like a person's browser. The command line
(`perceo snapshot`, `perceo find`) does not use this rule.

## The `empty:` line

When a page has no readable words at all, the top line is followed by one more
line, `empty: no readable text; <why>`. The reason is the earliest in this
list that applies:

| What the line says (shortened) | Meaning |
|---|---|
| `the server answered HTTP 403 (an error or a refusal)` | the server sent an error status |
| `it was sent to a sign-in or consent page (...)` | the content needs a login, or an answer on a cookie-consent page |
| `it was redirected to ...` | the page moved to another address, which has no text |
| `the server's page has no text, and no scripts to add any` | there is nothing to read |
| `it is built by scripts, and scripts are off for this page` | `javascript: never` was set for the page |
| `it is built by scripts, which have not been run` | its scripts were not run for this answer (also: not for the answer to a form) |
| `it is built by scripts, and loading it with them failed` | the reading with scripts did not load |
| `its scripts stopped with 4 uncaught errors, likely something Perceo's engine lacks` | the page needs a browser feature Perceo does not have |
| `its scripts had not finished when the time limit ended them` | the scripts were still busy after their 8 seconds |
| `its scripts ran and added no text: ...` | it may need a login, a consent, or a missing browser feature |

For example: `empty: no readable text; its scripts stopped with 4 uncaught
errors, likely something Perceo's engine lacks` (YouTube, 22 Dec 2026). Pages
with any text never get this line, and robot-check answers do not either. The
reason is Perceo's reading of what it saw, not a diagnosis. The top line of an
empty page says "1 words": the level marker line is counted.

## The token count

The last line of every answer, `tokens 382 (cl100k)`, is the length of that
answer counted with cl100k, OpenAI's tokenizer, inside Perceo. Other models
count differently, Claude included, but the count lets an agent see what each
step costs and choose a smaller one next time.
