# Security

Perceo is alpha software kept by one person. Only the latest release gets fixes.

## Reporting a problem

Please report it privately: on this repository's **Security** tab, choose
**Report a vulnerability**. That form reaches the maintainer only. Do not open a
public issue for it.

Useful in a report: the version (`perceo --version`), your system, a page or
command that shows the problem, and what an attacker gains from it. You will get
a reply within 7 days. When a fix ships, the release notes say what it fixed
and, if you want, who reported it. There is no bug bounty.

## What counts

Perceo reads pages that may be hostile, on your own machine. These are the
problems we most want to hear about:

- a page that makes Perceo read or change files, run programs, or reach
  addresses on your private network (it refuses private addresses on purpose);
- a page whose scripts get out of V8, the JavaScript engine they run in;
- text a person cannot see that reaches the model at levels 0 or 1, or through
  `find`, in a way the README does not already list;
- the install script installing something other than the release it names, or
  skipping the checksum.

## Known limits, not news

These are written down in the README and need no report, though new examples
are welcome as ordinary issues:

- At level 2, 7 of our 100 hidden-text test pages reached the model.
- Screen-reader-only text can name a button or field, up to 80 characters.
- Page scripts run with your user's rights and no sandbox beyond V8 itself.
- The binaries are not signed; the checksum shows only that the download is intact.
