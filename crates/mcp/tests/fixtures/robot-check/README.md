# Robot-check fixtures

Pages that imitate robot checks (challenge pages a site sends instead of the
page asked for), and ordinary pages that must not be taken for one. Served by
`crates/mcp/tests/tools.rs` on loopback; the rule is in `src/robot_check.rs`.

| File | Imitates | Status |
|---|---|---|
| `cloudflare-npm-react.html` | www.npmjs.com/package/react, as read after the challenge's scripts ran (alpha, 21 Dec 2026) | 403 |
| `cloudflare-stackoverflow.html` | stackoverflow.com/questions, the same (alpha, 21 Dec 2026) | 403 |
| `cloudflare-server-html.html` | Cloudflare's challenge HTML before any script runs; its inline script must never run | 403 |
| `duckduckgo-search-form.html`, `duckduckgo-anomaly.html` | lite.duckduckgo.com: a search answered with a challenge (task `form-duckduckgo-lite`) | 200 |
| `press-and-hold.html` | a HUMAN (PerimeterX) "Press & Hold" page, as on wayfair.com | 403 |
| `article-about-captcha.html` | an ordinary article that quotes challenge wordings: **not** a robot check | 200 |
| `signup-with-recaptcha.html` | an ordinary form "protected by reCAPTCHA": **not** a robot check | 200 |
| `reddit-js-challenge.html` | www.reddit.com/r/programming/ (alpha, 21 Dec 2026): a proof-of-work form sent by a script; the token is a placeholder and the script a stand-in | 200 |
| `aws-waf-amazon.html` | www.amazon.com (alpha, 21 Dec 2026): AWS WAF's challenge, keys replaced by placeholders | 202 |
| `aws-waf-sdk-ordinary.html` | an ordinary page that loads AWS WAF's script for its form: **not** a robot check | 200 |

`real/` holds Perceo's own answers on the two real pages during the alpha
(21 Dec 2026), copied unchanged, as the evidence the first two imitate.
`npm-react-attempt1-connect-timeout.json` is a first try that failed on the
network, kept because it came with them.
