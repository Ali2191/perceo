# Empty-page fixtures

Pages with no visible text, one for each reason the MCP server gives in its
`empty:` line (rule in `src/empty.rs`), and one short page that must get no
such line. Served by `crates/mcp/tests/tools.rs` under `/empty/`.

| Route | File | Status | Expected reason |
|---|---|---|---|
| `scripts-fail` | `scripts-fail.html` (imitates youtube.com, alpha, 21 Dec 2026) | 200 | its scripts stopped with an uncaught error; with `javascript: never`, scripts are off |
| `scripts-unfinished` | `scripts-unfinished.html` | 200 | its scripts had not finished |
| `blank` | `blank.html` | 200 | the server's page has no text |
| `refused` | `refused.html` | 403 | the server answered HTTP 403 |
| `moved` | (redirect to `blank`) | 302 | it was redirected |
| `account` | (redirect to `/accounts/signin`, `sign-in.html`) | 302 | a sign-in or consent page |
| `short` | `short.html` | 200 | **none**: one word is short, not empty |
