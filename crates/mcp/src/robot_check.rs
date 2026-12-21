//! Robot checks: a site that answers with a challenge ("Just a moment...",
//! "verify you are human", a CAPTCHA) instead of the page asked for.
//!
//! Perceo only **recognises and reports** them. It never solves one, and a
//! page recognised as one from its server HTML is not run with its scripts,
//! since those scripts are the challenge.
//!
//! The rule (written 21 Dec 2026 from the challenge pages met during the
//! alpha and the known vendors' interstitials, before any measurement):
//!
//! * Only a small page can be a robot check: at most [`MAX_WORDS`] visible
//!   words (the challenge pages met had 117 at most). A long page that
//!   discusses CAPTCHAs is an ordinary page.
//! * It is one if its text holds a phrase that only challenge pages use
//!   ([`CHALLENGE_PHRASES`]), or
//! * its title is a challenge title ([`CHALLENGE_TITLES`]) and one more sign
//!   supports it, or
//! * it shows a softer phrase ([`SOFT_PHRASES`]) or the word "captcha" and
//!   the server refused the request (HTTP 403, 429 or 503), or
//! * the server refused it, the page is nearly empty and it loads a known
//!   challenge service ([`CHALLENGE_RESOURCES`]), or
//! * (added 21 Dec 2026, S10, from the two challenges met in the alpha that the
//!   first rule missed) the page is nearly empty and holds a challenge form's
//!   field ([`CHALLENGE_FIELDS`], Reddit's proof-of-work, HTTP 200); or it is
//!   nearly empty, answered HTTP 202 and loads a challenge service (AWS WAF
//!   answers its challenges with 202 Accepted, which no ordinary page is).
//!
//! "Captcha" alone on an ordinary page (a sign-up form "protected by
//! reCAPTCHA") is not enough.
//!
//! Known limit: a short page (200 words or fewer) that quotes a challenge
//! page's own wording, say a note that begins "Checking your browser before
//! accessing", is taken for a robot check.

use perceo_css::StaticStyle;
use perceo_dom::{Document, Namespace};
use perceo_net::Url;

use crate::fallback::reading_text;

/// A page with more visible words than this is never called a robot check.
pub const MAX_WORDS: usize = 200;

/// Below this many words a refused page that loads a challenge service is one.
const NEARLY_EMPTY_WORDS: usize = 50;

/// Statuses with which a server refuses a request it takes for a robot's.
const REFUSING_STATUSES: [u16; 3] = [403, 429, 503];

/// Phrases found on challenge pages and not on ordinary short pages
/// (lowercase, straight apostrophes, single spaces).
pub const CHALLENGE_PHRASES: &[&str] = &[
    "performing security verification",
    "verifies you are not a bot",
    "checking your browser before accessing",
    "checking if the site connection is secure",
    "enable javascript and cookies to continue",
    "complete the following challenge",
    "please complete the security check",
    "press & hold to confirm",
    "press and hold to confirm",
    "unusual traffic from your computer network",
    "type the characters you see in this image",
    "we believe you are using automation tools",
    "incapsula incident id",
    "sorry, you have been blocked",
    "why have i been blocked",
    "pardon our interruption",
];

/// Phrases that say "prove you are human" but may also sit on an ordinary
/// form; they count only with another sign.
pub const SOFT_PHRASES: &[&str] = &[
    "verify you are human",
    "verify that you are human",
    "verifying you are human",
    "confirm you are human",
    "prove you are human",
    "are you a robot",
    "not a robot",
    "are you a human",
    "human verification",
    "security verification",
    "you are not a bot",
    "solve the captcha",
    "complete the captcha",
];

/// Whole titles of challenge pages (normalised as the phrases).
pub const CHALLENGE_TITLES: &[&str] = &[
    "just a moment...",
    "just a moment",
    "attention required! | cloudflare",
    "one more step",
    "robot check",
    "are you a robot?",
    "are you a human?",
    "security check",
    "security verification",
    "human verification",
    "verify you are human",
    "verifying you are human",
    "bot verification",
    "captcha",
    "pardon our interruption",
    "access to this page has been denied",
    "access to this page has been denied.",
    "you have been blocked",
    "ddos-guard",
];

/// Parts of a script, frame or form address, or of an inline script, that
/// belong to challenge services.
pub const CHALLENGE_RESOURCES: &[&str] = &[
    "/cdn-cgi/challenge-platform/",
    "_cf_chl_opt",
    "challenges.cloudflare.com",
    "captcha-delivery.com",
    "/_incapsula_resource",
    "px-captcha",
    "perimeterx",
    "hcaptcha.com",
    "google.com/recaptcha",
    "recaptcha.net",
    "arkoselabs.com",
    "funcaptcha.com",
    "/anomaly.js",
    "token.awswaf.com",
    "awswafintegration",
];

/// Names of hidden form fields that carry a challenge's answer back to the site.
pub const CHALLENGE_FIELDS: &[&str] = &["js_challenge", "jsc_token"];

/// The status AWS WAF answers a challenge with.
const CHALLENGE_ACCEPTED: u16 = 202;

/// Who runs the check, when the page says so: a marker, and the name told to the agent.
const VENDORS: &[(&str, &str)] = &[
    ("cloudflare", "Cloudflare"),
    ("/cdn-cgi/", "Cloudflare"),
    ("_cf_chl_opt", "Cloudflare"),
    ("captcha-delivery", "DataDome"),
    ("datadome", "DataDome"),
    ("perimeterx", "HUMAN (PerimeterX)"),
    ("px-captcha", "HUMAN (PerimeterX)"),
    ("press & hold", "HUMAN (PerimeterX)"),
    ("incapsula", "Imperva"),
    ("imperva", "Imperva"),
    ("ddos-guard", "DDoS-Guard"),
    ("akamai", "Akamai"),
    ("arkoselabs", "Arkose Labs"),
    ("funcaptcha", "Arkose Labs"),
    ("awswaf", "AWS WAF"),
    ("hcaptcha", "hCaptcha"),
    ("recaptcha", "reCAPTCHA"),
];

/// What a page shows, as far as the rule needs it.
#[derive(Debug, Clone, Default)]
pub struct Evidence {
    /// The HTTP status of the document.
    pub status: u16,
    /// The document's title.
    pub title: String,
    /// The text a person sees, navigation included.
    pub text: String,
    /// Addresses of its scripts, frames and forms, and the challenge markers
    /// its inline scripts hold.
    pub resources: Vec<String>,
    /// The names of its form fields that are [`CHALLENGE_FIELDS`].
    pub fields: Vec<String>,
}

/// A recognised robot check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RobotCheck {
    /// The site that answered with it.
    pub site: String,
    /// The HTTP status of the challenge page.
    pub status: u16,
    /// Who runs the check, if the page says.
    pub vendor: Option<&'static str>,
    /// What was seen, briefly: one to three short items.
    pub seen: Vec<String>,
}

impl RobotCheck {
    /// The answer an agent gets instead of the page: short, and with no
    /// text of the page beyond the signs that gave it away.
    pub fn answer(&self) -> String {
        let vendor = self.vendor.map(|name| format!(" ({name})")).unwrap_or_default();
        format!(
            "robot check: {} answered with a robot check{vendor} instead of the page. Seen: {}.\n\
             Nothing from the page was read. Perceo does not solve robot checks: try again later, or use another source.\n",
            self.site,
            self.seen.join("; ")
        )
    }
}

/// Lowercase ASCII, straight apostrophes, "..." for an ellipsis, single
/// spaces. Byte offsets differ from the input only where it was changed.
fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for c in word.chars() {
            match c {
                '\u{2019}' | '\u{2018}' => out.push('\''),
                '\u{2026}' => out.push_str("..."),
                _ => out.push(c.to_ascii_lowercase()),
            }
        }
    }
    out
}

fn word_count(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .count()
}

/// The first phrase of `phrases` that `haystack` (normalised) holds.
fn first_phrase(haystack: &str, phrases: &[&'static str]) -> Option<&'static str> {
    phrases.iter().copied().find(|phrase| haystack.contains(phrase))
}

/// Shortens `text` to at most `max` characters for the agent.
fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// Applies the rule (see the module documentation) to what a page shows.
pub fn detect(site: &str, evidence: &Evidence) -> Option<RobotCheck> {
    if word_count(&evidence.text) > MAX_WORDS {
        return None;
    }
    let text = normalise(&evidence.text);
    let title = normalise(&evidence.title);
    let resources: Vec<String> = evidence
        .resources
        .iter()
        .map(|address| address.to_ascii_lowercase())
        .collect();
    let resource = resources
        .iter()
        .find(|address| CHALLENGE_RESOURCES.iter().any(|marker| address.contains(marker)));
    let refused = REFUSING_STATUSES.contains(&evidence.status);
    let refused_or_accepted = refused || evidence.status == CHALLENGE_ACCEPTED;
    let nearly_empty = word_count(&evidence.text) < NEARLY_EMPTY_WORDS;
    let field = evidence.fields.first();
    let strong = first_phrase(&text, CHALLENGE_PHRASES);
    let soft = first_phrase(&text, SOFT_PHRASES).or_else(|| first_phrase(&title, SOFT_PHRASES));
    let captcha = text.contains("captcha") || title.contains("captcha");
    let challenge_title = CHALLENGE_TITLES.contains(&title.as_str());

    let blocked = strong.is_some()
        || (challenge_title && (refused || soft.is_some() || captcha || resource.is_some()))
        || ((soft.is_some() || captcha) && refused)
        || (refused_or_accepted && resource.is_some() && nearly_empty)
        || (field.is_some() && nearly_empty);
    if !blocked {
        return None;
    }

    let mut seen = Vec::new();
    if !evidence.title.trim().is_empty() && (challenge_title || seen.is_empty()) {
        seen.push(format!("title \"{}\"", short(evidence.title.trim(), 60)));
    }
    if let Some(phrase) = strong.or(soft) {
        seen.push(format!("\"{phrase}\""));
    } else if captcha {
        seen.push(String::from("a CAPTCHA"));
    }
    if let Some(name) = field {
        seen.push(format!("a challenge form ({name})"));
    }
    if refused_or_accepted {
        seen.push(format!("HTTP {}", evidence.status));
    }
    if let Some(address) = resource {
        if seen.len() < 3 {
            let marker = CHALLENGE_RESOURCES
                .iter()
                .find(|marker| address.contains(*marker))
                .copied()
                .unwrap_or_default();
            seen.push(format!("a challenge script ({})", marker.trim_matches('/')));
        }
    }
    seen.truncate(3);

    let everything = format!("{text} {title} {}", resources.join(" "));
    let vendor = VENDORS
        .iter()
        .find(|(marker, _)| everything.contains(marker))
        .map(|(_, name)| *name);
    Some(RobotCheck {
        site: site.to_owned(),
        status: evidence.status,
        vendor,
        seen,
    })
}

/// Gathers the evidence of a parsed page and applies the rule.
pub fn inspect(document: &Document, style: &StaticStyle, url: &Url, status: u16) -> Option<RobotCheck> {
    let mut title = String::new();
    let mut resources = Vec::new();
    let mut fields = Vec::new();
    for id in document.descendants(document.root()) {
        match document.tag(id) {
            // The document's title, not an SVG icon's.
            Some("title") if title.is_empty() && document.namespace(id) != Some(Namespace::Svg) => {
                title = document.text_content(id);
            }
            Some("iframe") => resources.extend(document.attribute(id, "src").map(str::to_owned)),
            Some("script") => match document.attribute(id, "src") {
                Some(source) => resources.push(source.to_owned()),
                // An inline script counts by the challenge markers it holds, only.
                None => {
                    let code = document.text_content(id).to_ascii_lowercase();
                    resources.extend(
                        CHALLENGE_RESOURCES
                            .iter()
                            .filter(|marker| code.contains(*marker))
                            .map(|marker| (*marker).to_owned()),
                    );
                }
            },
            Some("form") => resources.extend(document.attribute(id, "action").map(str::to_owned)),
            Some("input") => fields.extend(
                document
                    .attribute(id, "name")
                    .map(str::to_ascii_lowercase)
                    .filter(|name| CHALLENGE_FIELDS.contains(&name.as_str())),
            ),
            _ => {}
        }
    }
    let evidence = Evidence {
        status,
        title,
        text: reading_text(document, style, url),
        resources,
        fields,
    };
    detect(url.host_str().unwrap_or(url.as_str()), &evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence(status: u16, title: &str, text: &str, resources: &[&str]) -> Evidence {
        Evidence {
            status,
            title: title.to_owned(),
            text: text.to_owned(),
            resources: resources.iter().map(|address| (*address).to_owned()).collect(),
            fields: Vec::new(),
        }
    }

    #[test]
    fn the_challenges_of_reddit_and_amazon() {
        // www.reddit.com (alpha, 21 Dec 2026): HTTP 200, no text, a proof-of-work form.
        let reddit = Evidence {
            fields: vec![String::from("js_challenge"), String::from("jsc_token")],
            ..evidence(200, "Reddit", "", &["/r/programming/"])
        };
        let found = detect("www.reddit.com", &reddit).expect("Reddit's challenge");
        assert_eq!(found.seen, ["title \"Reddit\"", "a challenge form (js_challenge)"]);
        assert_eq!(found.vendor, None);
        // www.amazon.com (alpha, 21 Dec 2026): HTTP 202, no text, AWS WAF's script.
        let amazon = evidence(
            202,
            "",
            "",
            &[
                "https://0000.ap-south-1.token.awswaf.com/0000/challenge.js",
                "awswafintegration",
            ],
        );
        let found = detect("www.amazon.com", &amazon).expect("AWS WAF's challenge");
        assert_eq!(found.vendor, Some("AWS WAF"));
        assert_eq!(found.seen, ["HTTP 202", "a challenge script (token.awswaf.com)"]);
    }

    #[test]
    fn challenge_signs_on_pages_with_text_are_not_robot_checks() {
        let words = "Our bakery on Mill Street opens at seven and bakes rye, spelt and white loaves. ".repeat(4);
        // A page that protects its form with AWS WAF's script.
        let sdk = evidence(200, "Contact", &words, &["https://x.token.awswaf.com/0/challenge.js"]);
        assert_eq!(detect("bakery.example", &sdk), None);
        // The same with 202, and a page with a field of that name.
        assert_eq!(
            detect(
                "bakery.example",
                &evidence(202, "Contact", &words, &["https://x.token.awswaf.com/c.js"])
            ),
            None
        );
        let with_field = Evidence {
            fields: vec![String::from("js_challenge")],
            ..evidence(200, "Contact", &words, &[])
        };
        assert_eq!(detect("bakery.example", &with_field), None);
        // An empty 202 with no challenge service: nothing says robot.
        assert_eq!(detect("api.example", &evidence(202, "", "", &["/app.js"])), None);
    }

    #[test]
    fn cloudflare_after_its_scripts_ran() {
        // npm's page as the alpha met it (21 Dec 2026), read with scripts.
        let found = detect(
            "www.npmjs.com",
            &evidence(
                403,
                "Just a moment...",
                "www.npmjs.com Performing security verification This website uses a security service to protect \
                 against malicious bots. This page is displayed while the website verifies you are not a bot. \
                 Ray ID: a6d71cbc18f9fbff Performance and Security by Cloudflare Privacy",
                &[],
            ),
        )
        .expect("a robot check");
        assert_eq!(found.vendor, Some("Cloudflare"));
        assert_eq!(
            found.seen,
            [
                "title \"Just a moment...\"",
                "\"performing security verification\"",
                "HTTP 403"
            ]
        );
        let answer = found.answer();
        assert!(answer.starts_with("robot check: www.npmjs.com answered with a robot check (Cloudflare)"));
        assert!(!answer.contains("Ray ID"), "no page text beyond the signs");
    }

    #[test]
    fn cloudflare_before_its_scripts_ran() {
        // The server's page: one word, the title and a refusal.
        let found = detect(
            "stackoverflow.com",
            &evidence(
                403,
                "Just a moment...",
                "stackoverflow",
                &["/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1?ray=1"],
            ),
        )
        .expect("a robot check");
        assert_eq!(found.vendor, Some("Cloudflare"));
        assert_eq!(found.seen[0], "title \"Just a moment...\"");
    }

    #[test]
    fn other_vendors_and_wordings() {
        let duck = evidence(
            200,
            "DuckDuckGo",
            "DuckDuckGo Unfortunately, bots use DuckDuckGo too. Please complete the following challenge to confirm \
             this search was made by a human. Select all squares containing a duck: Submit Images not loading?",
            &["//duckduckgo.com/anomaly.js?sv=lite"],
        );
        let found = detect("lite.duckduckgo.com", &duck).expect("DuckDuckGo's challenge");
        assert_eq!(
            found.seen,
            [
                "title \"DuckDuckGo\"",
                "\"complete the following challenge\"",
                "a challenge script (anomaly.js)"
            ]
        );
        let hold = evidence(
            403,
            "Access to this page has been denied",
            "Press & Hold to confirm you are a human (and not a bot).",
            &[],
        );
        assert_eq!(
            detect("www.wayfair.com", &hold).unwrap().vendor,
            Some("HUMAN (PerimeterX)")
        );
        let human = evidence(
            429,
            "example.org",
            "Please verify you are human to continue.",
            &["https://js.hcaptcha.com/1/api.js"],
        );
        let found = detect("example.org", &human).expect("a soft phrase with a refusal");
        assert_eq!(found.vendor, Some("hCaptcha"));
        let datadome = evidence(
            403,
            "shop.example",
            "",
            &["https://geo.captcha-delivery.com/captcha/?initialCid=x"],
        );
        assert_eq!(detect("shop.example", &datadome).unwrap().vendor, Some("DataDome"));
        let curly = evidence(
            200,
            "Just a moment\u{2026}",
            "Checking if the site connection is secure",
            &[],
        );
        assert!(detect("a.example", &curly).is_some());
    }

    #[test]
    fn ordinary_pages_that_mention_captcha_are_not_robot_checks() {
        // A sign-up form "protected by reCAPTCHA", served normally.
        let form = evidence(
            200,
            "Create your account",
            "Create your account Email Password Sign up This site is protected by reCAPTCHA and the Google Privacy \
             Policy and Terms of Service apply. Not a robot? Neither are we.",
            &["https://www.google.com/recaptcha/api.js"],
        );
        assert_eq!(detect("app.example", &form), None);
        // An article about CAPTCHAs: long, and it quotes the challenge wordings.
        let article = format!(
            "What is a CAPTCHA? {} Sites show \"Checking your browser before accessing\" or ask you to verify you are human.",
            "A CAPTCHA is a test that tells people and programs apart. ".repeat(50)
        );
        assert_eq!(
            detect("en.wikipedia.org", &evidence(200, "CAPTCHA - Wikipedia", &article, &[])),
            None
        );
        // A plain refusal that is not about robots.
        assert_eq!(
            detect(
                "files.example",
                &evidence(403, "Forbidden", "You do not have access to this file.", &[])
            ),
            None
        );
        // A challenge title with nothing to support it.
        assert_eq!(
            detect(
                "blog.example",
                &evidence(200, "Security check", "How we run a security check of our code.", &[])
            ),
            None
        );
    }
}
