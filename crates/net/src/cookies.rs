//! A basic cookie jar (RFC 6265), one per client.
//!
//! What it does: name/value, `Domain`, `Path`, `Secure`, `Max-Age` and
//! `Expires`, the `__Host-` and `__Secure-` prefixes, deletion, and limits on
//! size and count. Secure cookies are only accepted from and sent to `https`.
//!
//! What it does not do (yet), in order of how much it matters:
//!
//! * **No public suffix list.** A `Domain` must have at least two labels and
//!   must be the request host or a parent of it, but a multi-label public
//!   suffix (`co.uk`) is not recognised as one. Within one jar that lets a
//!   site set a cookie for its whole suffix; jars are never shared between
//!   sessions.
//! * `SameSite` is ignored, and there is no partitioning by top-level site.
//! * `HttpOnly` is parsed but has no effect until page scripts can read cookies.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use url::Url;

const MAX_COOKIE_BYTES: usize = 4096;
const MAX_COOKIES: usize = 300;
const MAX_COOKIES_PER_DOMAIN: usize = 50;

#[derive(Debug, Clone)]
struct Cookie {
    name: String,
    value: String,
    /// Lower case, without a leading dot.
    domain: String,
    /// True if the cookie had no `Domain` attribute: only the exact host gets it.
    host_only: bool,
    path: String,
    secure: bool,
    expires: Option<SystemTime>,
}

/// The cookies of one client. Cookie values are secrets: `Debug` prints only a count.
#[derive(Default)]
pub struct CookieJar {
    cookies: Vec<Cookie>,
}

impl std::fmt::Debug for CookieJar {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "CookieJar({} cookies)", self.cookies.len())
    }
}

impl CookieJar {
    /// An empty jar.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of cookies held, expired ones included until they are next looked at.
    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    /// True if the jar holds nothing.
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    /// Applies one `Set-Cookie` header value received from `url`. Invalid or
    /// disallowed cookies are ignored, as the standard requires.
    pub fn store(&mut self, url: &Url, set_cookie: &str, now: SystemTime) {
        let Some(cookie) = parse(url, set_cookie, now) else {
            return;
        };
        self.cookies
            .retain(|held| !(held.name == cookie.name && held.domain == cookie.domain && held.path == cookie.path));
        if cookie.expires.is_some_and(|at| at <= now) {
            return; // an expiry in the past is how a server deletes a cookie
        }
        self.cookies.retain(|held| held.expires.is_none_or(|at| at > now));
        let same_domain = self.cookies.iter().filter(|held| held.domain == cookie.domain).count();
        if same_domain >= MAX_COOKIES_PER_DOMAIN {
            // Oldest first: the vector is in insertion order.
            if let Some(oldest) = self.cookies.iter().position(|held| held.domain == cookie.domain) {
                self.cookies.remove(oldest);
            }
        }
        if self.cookies.len() >= MAX_COOKIES {
            self.cookies.remove(0);
        }
        self.cookies.push(cookie);
    }

    /// The `Cookie` header value for a request to `url`, or `None` if no cookie applies.
    pub fn header(&self, url: &Url, now: SystemTime) -> Option<String> {
        let host = url.host_str()?.to_ascii_lowercase();
        let is_https = url.scheme() == "https";
        let mut matching: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| cookie.expires.is_none_or(|at| at > now))
            .filter(|cookie| !cookie.secure || is_https)
            .filter(|cookie| {
                if cookie.host_only {
                    cookie.domain == host
                } else {
                    domain_matches(&host, &cookie.domain)
                }
            })
            .filter(|cookie| path_matches(url.path(), &cookie.path))
            .collect();
        if matching.is_empty() {
            return None;
        }
        // Longer paths first; the sort is stable, so equal paths keep creation order.
        matching.sort_by_key(|cookie| std::cmp::Reverse(cookie.path.len()));
        let pairs: Vec<String> = matching
            .iter()
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        Some(pairs.join("; "))
    }
}

fn parse(url: &Url, set_cookie: &str, now: SystemTime) -> Option<Cookie> {
    if set_cookie.len() > MAX_COOKIE_BYTES || set_cookie.bytes().any(|byte| byte < 0x20 && byte != b'\t') {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let is_https = url.scheme() == "https";
    let mut parts = set_cookie.split(';');
    let (name, value) = parts.next()?.split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() {
        return None;
    }

    let mut domain: Option<String> = None;
    let mut path: Option<String> = None;
    let mut secure = false;
    let mut max_age: Option<i64> = None;
    let mut expires: Option<SystemTime> = None;
    for attribute in parts {
        let (key, attribute_value) = match attribute.split_once('=') {
            Some((key, attribute_value)) => (key.trim(), attribute_value.trim()),
            None => (attribute.trim(), ""),
        };
        if key.eq_ignore_ascii_case("domain") {
            let cleaned = attribute_value
                .strip_prefix('.')
                .unwrap_or(attribute_value)
                .to_ascii_lowercase();
            if !cleaned.is_empty() {
                domain = Some(cleaned);
            }
        } else if key.eq_ignore_ascii_case("path") {
            path = attribute_value.starts_with('/').then(|| attribute_value.to_owned());
        } else if key.eq_ignore_ascii_case("secure") {
            secure = true;
        } else if key.eq_ignore_ascii_case("max-age") {
            max_age = attribute_value.parse().ok().or(max_age);
        } else if key.eq_ignore_ascii_case("expires") {
            expires = parse_http_date(attribute_value).or(expires);
        }
    }

    if secure && !is_https {
        return None;
    }
    if name.starts_with("__Secure-") && !secure {
        return None;
    }
    if name.starts_with("__Host-") && (!secure || domain.is_some() || path.as_deref() != Some("/")) {
        return None;
    }
    let (domain, host_only) = match domain {
        Some(domain) => {
            let host_is_ip = host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[');
            if host_is_ip || !domain.contains('.') || !domain_matches(&host, &domain) {
                return None;
            }
            (domain, false)
        }
        None => (host, true),
    };
    // Max-Age wins over Expires.
    let expires = match max_age {
        Some(seconds) if seconds <= 0 => Some(UNIX_EPOCH),
        Some(seconds) => now.checked_add(Duration::from_secs(seconds.unsigned_abs())),
        None => expires,
    };
    Some(Cookie {
        name: name.to_owned(),
        value: value.to_owned(),
        domain,
        host_only,
        path: path.unwrap_or_else(|| default_path(url.path())),
        secure,
        expires,
    })
}

/// True if `host` is `domain` or a subdomain of it.
fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.'))
}

/// RFC 6265 section 5.1.4: the directory of the request path.
fn default_path(request_path: &str) -> String {
    match request_path.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(last_slash) if request_path.starts_with('/') => request_path[..last_slash].to_owned(),
        Some(_) => String::from("/"),
    }
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    request_path == cookie_path
        || request_path
            .strip_prefix(cookie_path)
            .is_some_and(|rest| cookie_path.ends_with('/') || rest.starts_with('/'))
}

/// Parses the date formats servers use in `Expires` (`Wed, 21 Oct 2026 07:28:00 GMT`
/// and its dashed and two-digit-year variants). `None` if it is not a date.
fn parse_http_date(text: &str) -> Option<SystemTime> {
    let mut day: Option<u64> = None;
    let mut month: Option<u64> = None;
    let mut year: Option<u64> = None;
    let mut time: Option<(u64, u64, u64)> = None;
    for token in text.split([' ', ',', '-']).filter(|token| !token.is_empty()) {
        if time.is_none() && token.contains(':') {
            let mut fields = token.split(':').map(|field| field.parse::<u64>().ok());
            if let (Some(Some(h)), Some(Some(m)), Some(Some(s))) = (fields.next(), fields.next(), fields.next()) {
                time = Some((h, m, s));
            }
        } else if let Ok(number) = token.parse::<u64>() {
            if day.is_none() && token.len() <= 2 {
                day = Some(number);
            } else if year.is_none() {
                year = Some(match number {
                    0..=69 => number + 2000,
                    70..=99 => number + 1900,
                    _ => number,
                });
            }
        } else if month.is_none() && token.len() >= 3 {
            const MONTHS: [&str; 12] = [
                "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
            ];
            let prefix = token[..3].to_ascii_lowercase();
            month = MONTHS
                .iter()
                .position(|name| *name == prefix)
                .map(|index| index as u64 + 1);
        }
    }
    let (day, month, year, (hour, minute, second)) = (day?, month?, year?, time?);
    if !(1..=31).contains(&day) || !(1601..=9999).contains(&year) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days since 1970-01-01 (civil-from-days, proleptic Gregorian). Years
    // before 1970 are in the past for our purposes: clamp to the epoch.
    if year < 1970 {
        return Some(UNIX_EPOCH);
    }
    let (y, m) = if month <= 2 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let era = y / 400;
    let year_of_era = y % 400;
    let day_of_year = (153 * m + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = (era * 146_097 + day_of_era).checked_sub(719_468)?;
    UNIX_EPOCH.checked_add(Duration::from_secs(days * 86_400 + hour * 3600 + minute * 60 + second))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    const NOW: u64 = 1_800_000_000; // 2027-01-15

    fn jar_with(from: &str, cookies: &[&str]) -> CookieJar {
        let mut jar = CookieJar::new();
        for cookie in cookies {
            jar.store(&url(from), cookie, at(NOW));
        }
        jar
    }

    fn sent(jar: &CookieJar, to: &str) -> Option<String> {
        jar.header(&url(to), at(NOW))
    }

    #[test]
    fn a_host_only_cookie_goes_back_to_that_host_only() {
        let jar = jar_with("https://example.com/a/b", &["sid=abc123"]);
        assert_eq!(sent(&jar, "https://example.com/a/c").as_deref(), Some("sid=abc123"));
        assert_eq!(sent(&jar, "https://www.example.com/a/c"), None);
        assert_eq!(sent(&jar, "https://example.org/a/c"), None);
        assert_eq!(sent(&jar, "https://example.com/other"), None, "default path is /a");
    }

    #[test]
    fn a_domain_cookie_covers_subdomains_but_cannot_be_set_for_other_sites() {
        let jar = jar_with(
            "https://www.example.com/",
            &["a=1; Domain=example.com; Path=/", "b=2; Domain=.Example.COM"],
        );
        assert_eq!(sent(&jar, "https://example.com/").as_deref(), Some("a=1; b=2"));
        assert_eq!(sent(&jar, "https://api.example.com/x").as_deref(), Some("a=1; b=2"));
        assert_eq!(sent(&jar, "https://badexample.com/"), None);

        let refused = jar_with(
            "https://www.example.com/",
            &[
                "x=1; Domain=other.com",
                "y=1; Domain=com",
                "z=1; Domain=api.example.com",
            ],
        );
        assert!(refused.is_empty());
        assert!(jar_with("http://127.0.0.1:8080/", &["x=1; Domain=127.0.0.1"]).is_empty());
        assert_eq!(jar_with("http://127.0.0.1:8080/", &["x=1"]).len(), 1);
    }

    #[test]
    fn paths_match_on_whole_segments_and_longer_paths_come_first() {
        let jar = jar_with(
            "https://example.com/",
            &["root=1; Path=/", "docs=2; Path=/docs", "api=3; Path=/docs/api/"],
        );
        assert_eq!(
            sent(&jar, "https://example.com/docs/api/v1").as_deref(),
            Some("api=3; docs=2; root=1")
        );
        assert_eq!(
            sent(&jar, "https://example.com/docs").as_deref(),
            Some("docs=2; root=1")
        );
        assert_eq!(sent(&jar, "https://example.com/docsearch").as_deref(), Some("root=1"));
    }

    #[test]
    fn secure_cookies_need_https_both_ways() {
        let jar = jar_with("https://example.com/", &["s=1; Secure; Path=/", "p=2; Path=/"]);
        assert_eq!(sent(&jar, "https://example.com/").as_deref(), Some("s=1; p=2"));
        assert_eq!(sent(&jar, "http://example.com/").as_deref(), Some("p=2"));
        assert!(jar_with("http://example.com/", &["s=1; Secure"]).is_empty());
    }

    #[test]
    fn prefixes_are_enforced() {
        let jar = jar_with(
            "https://example.com/",
            &[
                "__Host-ok=1; Secure; Path=/",
                "__Host-nopath=1; Secure",
                "__Host-domain=1; Secure; Path=/; Domain=example.com",
                "__Secure-ok=1; Secure",
                "__Secure-plain=1",
            ],
        );
        assert_eq!(
            sent(&jar, "https://example.com/").as_deref(),
            Some("__Host-ok=1; __Secure-ok=1")
        );
    }

    #[test]
    fn cookies_expire_and_can_be_deleted_or_replaced() {
        let mut jar = jar_with(
            "https://example.com/",
            &[
                "short=1; Max-Age=60; Path=/",
                "dated=2; Expires=Fri, 15 Jan 2027 08:01:00 GMT; Path=/",
                "session=3; Path=/",
                "gone=4; Path=/",
            ],
        );
        assert_eq!(jar.len(), 4);
        jar.store(&url("https://example.com/"), "gone=; Max-Age=0; Path=/", at(NOW));
        jar.store(&url("https://example.com/"), "session=new; Path=/", at(NOW));
        assert_eq!(
            sent(&jar, "https://example.com/").as_deref(),
            Some("short=1; dated=2; session=new")
        );
        // NOW is 08:00:00 that day; the dated cookie lives 60 s, the Max-Age one too.
        let later = jar.header(&url("https://example.com/"), at(NOW + 61));
        assert_eq!(later.as_deref(), Some("session=new"));
        // An Expires in the past deletes; Max-Age beats Expires.
        jar.store(
            &url("https://example.com/"),
            "session=x; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Path=/",
            at(NOW),
        );
        jar.store(
            &url("https://example.com/"),
            "both=1; Max-Age=600; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Path=/",
            at(NOW),
        );
        assert_eq!(
            jar.header(&url("https://example.com/"), at(NOW + 61)).as_deref(),
            Some("both=1")
        );
    }

    #[test]
    fn http_dates_are_parsed_in_the_spellings_servers_use() {
        let expected = Some(at(1_792_567_680)); // 2026-10-21T07:28:00Z
        for text in [
            "Wed, 21 Oct 2026 07:28:00 GMT",
            "Wed, 21-Oct-2026 07:28:00 GMT",
            "Wednesday, 21-Oct-26 07:28:00 GMT",
            "21 October 2026 07:28:00",
        ] {
            assert_eq!(parse_http_date(text), expected, "{text}");
        }
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(UNIX_EPOCH));
        assert_eq!(
            parse_http_date("Tue, 29 Feb 2028 00:00:00 GMT"),
            Some(at(1_835_395_200))
        );
        for text in [
            "",
            "soon",
            "Wed, 21 Oct 2026",
            "Wed, 41 Oct 2026 07:28:00 GMT",
            "Wed, 21 Oct 2026 27:28:00 GMT",
        ] {
            assert_eq!(parse_http_date(text), None, "{text}");
        }
    }

    #[test]
    fn malformed_and_oversized_cookies_are_ignored_and_the_jar_is_bounded() {
        let big = format!("big={}", "v".repeat(MAX_COOKIE_BYTES));
        let jar = jar_with(
            "https://example.com/",
            &["", "novalue", "=nameless", "ctl=a\u{1}b", &big],
        );
        assert!(jar.is_empty());

        let mut jar = CookieJar::new();
        for index in 0..MAX_COOKIES_PER_DOMAIN + 10 {
            jar.store(&url("https://example.com/"), &format!("c{index}=v; Path=/"), at(NOW));
        }
        assert_eq!(jar.len(), MAX_COOKIES_PER_DOMAIN);
        let header = sent(&jar, "https://example.com/").unwrap();
        assert!(
            !header.contains("c0=") && header.contains("c59="),
            "the oldest are evicted"
        );
        for index in 0..MAX_COOKIES {
            jar.store(&url(&format!("https://site{index}.example/")), "k=v", at(NOW));
        }
        assert_eq!(jar.len(), MAX_COOKIES);
        assert_eq!(
            format!("{jar:?}"),
            format!("CookieJar({MAX_COOKIES} cookies)"),
            "Debug never prints values"
        );
    }
}
