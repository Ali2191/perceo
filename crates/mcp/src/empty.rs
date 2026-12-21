//! Why a page shows nothing: one short line for the agent when the reading it
//! gets has no visible words, so that "no match" on an empty page is not taken
//! for "the answer is not on this page".
//!
//! The rule (written 21 Dec 2026, S10, from the empty pages met in the alpha:
//! Reddit, YouTube, Amazon), first match wins:
//!
//! 1. **refused**: the server answered with an error status (400 or more);
//! 2. **sign-in or consent**: the page's address is a sign-in or consent page
//!    ([`SIGN_IN_HOSTS`], [`SIGN_IN_SEGMENTS`]);
//! 3. **redirect**: the site sent the request to another address;
//! 4. **scripts**: the page has scripts, and they were off, failed, did not
//!    finish, could not be loaded, or ran and added nothing;
//! 5. **genuinely empty**: none of these; the server's page has no text.
//!
//! Robot checks are recognised before this ([`crate::robot_check`]) and get
//! their own answer. A page with even one visible word gets no line.

use perceo_net::Url;

/// Host names that begin with one of these are sign-in or consent services.
pub const SIGN_IN_HOSTS: &[&str] = &["accounts.", "login.", "signin.", "auth.", "sso.", "consent."];

/// Path segments (lowercase) that name a sign-in or consent page.
pub const SIGN_IN_SEGMENTS: &[&str] = &[
    "login",
    "log-in",
    "logon",
    "signin",
    "sign-in",
    "sign_in",
    "servicelogin",
    "auth",
    "oauth",
    "authorize",
    "sso",
    "consent",
];

/// Errors reported by a script run are capped at this many.
const ERRORS_CAPPED_AT: usize = 20;

/// What became of a page's scripts, as far as the reason needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scripts {
    /// The page has no scripts.
    None,
    /// The agent opened the page with `javascript: never`.
    Off,
    /// The page is the answer to a form, which is not loaded again with scripts.
    NotForForm,
    /// It has scripts that have not been run.
    NotRun,
    /// Loading the page again with its scripts failed.
    NotLoaded,
    /// They ran and stopped with this many uncaught errors (at least one).
    Failed(usize),
    /// A limit (time, timers) ended them before the page was ready.
    Unfinished,
    /// They ran to the end without errors.
    Finished,
}

/// What is known about a page that may be empty.
#[derive(Debug, Clone)]
pub struct Facts<'a> {
    /// Visible words in the reading the agent gets.
    pub words: usize,
    /// The HTTP status of the document.
    pub status: u16,
    /// The address the agent asked for.
    pub requested: &'a Url,
    /// The address of the page shown, after redirects.
    pub url: &'a Url,
    /// What became of its scripts.
    pub scripts: Scripts,
}

/// The line to show (without a newline), or `None` if the page has text.
pub fn why_empty(facts: &Facts<'_>) -> Option<String> {
    if facts.words > 0 {
        return None;
    }
    Some(format!("empty: no readable text; {}", reason(facts)))
}

fn reason(facts: &Facts<'_>) -> String {
    if facts.status >= 400 {
        return format!("the server answered HTTP {} (an error or a refusal)", facts.status);
    }
    if is_sign_in(facts.url) {
        return format!(
            "it was sent to a sign-in or consent page ({}): the content needs a login or an answer there",
            short(&host_and_path(facts.url), 70)
        );
    }
    if !same_page(facts.requested, facts.url) {
        return format!("it was redirected to {}", short(facts.url.as_str(), 90));
    }
    match facts.scripts {
        Scripts::None => String::from("the server's page has no text, and no scripts to add any"),
        Scripts::Off => String::from("it is built by scripts, and scripts are off for this page"),
        Scripts::NotForForm => String::from("it is built by scripts, which are not run for the answer to a form"),
        Scripts::NotRun => String::from("it is built by scripts, which have not been run"),
        Scripts::NotLoaded => String::from("it is built by scripts, and loading it with them failed"),
        Scripts::Failed(errors) => {
            let count = if errors >= ERRORS_CAPPED_AT {
                format!("{ERRORS_CAPPED_AT} or more uncaught errors")
            } else if errors == 1 {
                String::from("1 uncaught error")
            } else {
                format!("{errors} uncaught errors")
            };
            format!("its scripts stopped with {count}, likely something Perceo's engine lacks")
        }
        Scripts::Unfinished => String::from("its scripts had not finished when the time limit ended them"),
        Scripts::Finished => String::from(
            "its scripts ran and added no text: it may need a login, a consent, or something Perceo's engine lacks",
        ),
    }
}

fn is_sign_in(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    SIGN_IN_HOSTS.iter().any(|start| host.starts_with(start))
        || url
            .path_segments()
            .into_iter()
            .flatten()
            .any(|segment| SIGN_IN_SEGMENTS.contains(&segment.to_ascii_lowercase().as_str()))
}

/// Same host (ignoring a leading `www.`) and path (ignoring a final `/`):
/// a change of scheme, query or fragment alone is not a redirect elsewhere.
fn same_page(requested: &Url, shown: &Url) -> bool {
    let host = |url: &Url| {
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
    };
    let path = |url: &Url| url.path().trim_end_matches('/').to_owned();
    host(requested) == host(shown) && path(requested) == path(shown)
}

fn host_and_path(url: &Url) -> String {
    format!("{}{}", url.host_str().unwrap_or_default(), url.path())
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn line(words: usize, status: u16, requested: &str, shown: &str, scripts: Scripts) -> Option<String> {
        why_empty(&Facts {
            words,
            status,
            requested: &url(requested),
            url: &url(shown),
            scripts,
        })
    }

    const PAGE: &str = "https://shop.example/deals";

    #[test]
    fn a_page_with_one_word_has_no_line() {
        assert_eq!(line(1, 200, PAGE, PAGE, Scripts::None), None);
        assert_eq!(
            line(1, 403, PAGE, "https://accounts.example/login", Scripts::Failed(3)),
            None
        );
    }

    #[test]
    fn each_reason_in_order() {
        let says = |status, shown: &str, scripts| line(0, status, PAGE, shown, scripts).unwrap();
        assert!(says(403, "https://accounts.example/login", Scripts::Failed(1)).contains("HTTP 403"));
        assert!(says(
            200,
            "https://accounts.google.com/ServiceLogin?continue=x",
            Scripts::Failed(1)
        )
        .contains("sign-in or consent page (accounts.google.com/ServiceLogin)"));
        assert!(says(200, "https://shop.example/user/login", Scripts::None).contains("sign-in or consent"));
        assert!(says(200, "https://consent.example/", Scripts::None).contains("sign-in or consent"));
        assert!(says(200, "https://other.example/deals", Scripts::Failed(1))
            .ends_with("it was redirected to https://other.example/deals"));
        assert!(says(200, PAGE, Scripts::Failed(3)).contains("its scripts stopped with 3 uncaught errors"));
        assert!(says(200, PAGE, Scripts::Failed(1)).contains("with 1 uncaught error,"));
        assert!(says(200, PAGE, Scripts::Failed(20)).contains("20 or more uncaught errors"));
        assert!(says(200, PAGE, Scripts::Unfinished).contains("had not finished"));
        assert!(says(200, PAGE, Scripts::Off).contains("scripts are off for this page"));
        assert!(says(200, PAGE, Scripts::NotForForm).contains("answer to a form"));
        assert!(says(200, PAGE, Scripts::NotRun).contains("have not been run"));
        assert!(says(200, PAGE, Scripts::NotLoaded).contains("loading it with them failed"));
        assert!(says(200, PAGE, Scripts::Finished).contains("ran and added no text"));
        assert!(says(200, PAGE, Scripts::None).contains("the server's page has no text"));
        assert!(says(202, PAGE, Scripts::None).starts_with("empty: no readable text; "));
    }

    #[test]
    fn small_changes_of_address_are_not_redirects() {
        for shown in [
            "http://shop.example/deals",
            "https://www.shop.example/deals/",
            "https://shop.example/deals?ref=home#top",
        ] {
            let said = line(0, 200, PAGE, shown, Scripts::None).unwrap();
            assert!(!said.contains("redirected"), "{shown}: {said}");
        }
    }

    #[test]
    fn words_that_merely_contain_a_sign_in_word_do_not_count() {
        for shown in [
            "https://shop.example/authors/ann",
            "https://shop.example/blog/login-tips",
        ] {
            assert!(!is_sign_in(&url(shown)), "{shown}");
        }
        assert!(is_sign_in(&url("https://login.example/")));
        assert!(is_sign_in(&url("https://www.example.com/accounts/SignIn")));
    }

    #[test]
    fn lines_stay_short() {
        let long = format!("https://other.example/{}", "a".repeat(300));
        let said = line(0, 200, PAGE, &long, Scripts::None).unwrap();
        assert!(said.chars().count() <= 160, "{said}");
        let said = line(0, 200, PAGE, PAGE, Scripts::Finished).unwrap();
        assert!(said.chars().count() <= 160, "{said}");
    }
}
