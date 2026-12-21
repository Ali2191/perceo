# Contributing

Perceo is an alpha kept by one person. The most useful thing you can do is use
it on real pages and say where it goes wrong.

## What helps most

**A page that goes wrong.** Use the [bad page report](../../issues/new?template=bad-page.yml).
Give the page's address, what you asked (the tool call, or the question your
agent asked), what came back, and what you expected. Paste the answer as it
came, including its first line (how the page was read) and its last line (the
token count). Add `perceo --version`.

Pages that are worth reporting:

- the answer is on the page but `find` misses it, or returns far more than it needs;
- a page comes back empty, or with a reason that is wrong;
- a robot check that is not recognised, or an ordinary page taken for one;
- hidden text that reaches the model;
- a click, a form or a key that does nothing.

**A bug** that is not about one page (a crash, the install, the MCP connection):
use the [bug report](../../issues/new?template=bug.yml).

**A question:** open an issue and say it is a question.

Before sending, take out anything private: logged-in pages, tokens in URLs,
personal data on the page.

## Code

Open an issue before a large change, so we can agree on it first. Small fixes
can go straight to a pull request. Please:

- keep each change small, with a test that fails before it and passes after;
- run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo test --workspace` (no network needed);
- leave the benchmark's tasks, pass rules and targets as they are. They are
  fixed before results are seen, and changing them after would make the numbers
  meaningless. See [bench/README.md](bench/README.md).

How the code is laid out: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

By sending a contribution you agree that it is licensed under Apache-2.0, like
the rest of the project. Everyone taking part follows the
[code of conduct](CODE_OF_CONDUCT.md).
