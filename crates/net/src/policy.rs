//! The resource policy: does the model need this request?
//!
//! Every request the engine is about to make is put to the policy first. The
//! default refuses what a model cannot use (images, fonts, audio and video)
//! and what exists to observe the visitor (trackers, ad servers). A refusal is
//! decided before DNS: a blocked request costs no bytes at all.

use url::Url;

use crate::trackers;

/// What a request is for. The policy decides by kind, not by file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    /// A top-level navigation or a frame's document.
    Document,
    /// A stylesheet (fetched for visibility analysis).
    Stylesheet,
    /// A script.
    Script,
    /// `fetch()` / XHR from page script.
    Fetch,
    /// An image, including icons.
    Image,
    /// A web font.
    Font,
    /// Audio or video.
    Media,
    /// Anything else (beacons, manifests, prefetches).
    Other,
}

impl ResourceKind {
    /// A short lower-case name, used in request records.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Stylesheet => "stylesheet",
            Self::Script => "script",
            Self::Fetch => "fetch",
            Self::Image => "image",
            Self::Font => "font",
            Self::Media => "media",
            Self::Other => "other",
        }
    }
}

/// Why the policy refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockReason {
    /// The policy does not load this kind of resource.
    Kind(ResourceKind),
    /// The host is on the tracker blocklist.
    Tracker,
    /// The URL's scheme is not `http` or `https`.
    Scheme,
}

impl std::fmt::Display for BlockReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kind(kind) => write!(formatter, "{} resources are not loaded", kind.as_str()),
            Self::Tracker => formatter.write_str("the host is on the tracker blocklist"),
            Self::Scheme => formatter.write_str("only http and https are fetched"),
        }
    }
}

/// The policy's answer for one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Make the request.
    Fetch,
    /// Do not make it.
    Block(BlockReason),
}

/// Which requests are made. The default is the cost-first policy; widen it per
/// session for a task that needs more (for example images).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePolicy {
    /// Load images. Default: no.
    pub images: bool,
    /// Load web fonts. Default: no.
    pub fonts: bool,
    /// Load audio and video. Default: no.
    pub media: bool,
    /// Load stylesheets. Default: yes (the trust layer reads them).
    pub stylesheets: bool,
    /// Refuse sub-resources whose host is on the tracker blocklist. Default: yes.
    pub block_trackers: bool,
}

impl Default for ResourcePolicy {
    fn default() -> Self {
        Self {
            images: false,
            fonts: false,
            media: false,
            stylesheets: true,
            block_trackers: true,
        }
    }
}

impl ResourcePolicy {
    /// Decides whether a request for `url`, made for `kind`, goes out.
    ///
    /// The tracker list is not applied to documents: a navigation is something
    /// the agent asked for, and refusing it would be a surprise, not a saving.
    pub fn decide(&self, kind: ResourceKind, url: &Url) -> Decision {
        if !matches!(url.scheme(), "http" | "https") {
            return Decision::Block(BlockReason::Scheme);
        }
        let kind_allowed = match kind {
            ResourceKind::Image => self.images,
            ResourceKind::Font => self.fonts,
            ResourceKind::Media => self.media,
            ResourceKind::Stylesheet => self.stylesheets,
            ResourceKind::Document | ResourceKind::Script | ResourceKind::Fetch | ResourceKind::Other => true,
        };
        if !kind_allowed {
            return Decision::Block(BlockReason::Kind(kind));
        }
        if self.block_trackers && kind != ResourceKind::Document && url.host_str().is_some_and(trackers::is_tracker) {
            return Decision::Block(BlockReason::Tracker);
        }
        Decision::Fetch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decide(policy: &ResourcePolicy, kind: ResourceKind, url: &str) -> Decision {
        policy.decide(kind, &Url::parse(url).unwrap())
    }

    #[test]
    fn the_default_policy_loads_what_builds_the_page_and_nothing_else() {
        let policy = ResourcePolicy::default();
        for kind in [
            ResourceKind::Document,
            ResourceKind::Stylesheet,
            ResourceKind::Script,
            ResourceKind::Fetch,
        ] {
            assert_eq!(
                decide(&policy, kind, "https://example.com/x"),
                Decision::Fetch,
                "{kind:?}"
            );
        }
        for kind in [ResourceKind::Image, ResourceKind::Font, ResourceKind::Media] {
            assert_eq!(
                decide(&policy, kind, "https://example.com/x"),
                Decision::Block(BlockReason::Kind(kind)),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn trackers_are_blocked_as_subresources_but_not_as_navigations() {
        let policy = ResourcePolicy::default();
        let tracker = "https://www.google-analytics.com/analytics.js";
        assert_eq!(
            decide(&policy, ResourceKind::Script, tracker),
            Decision::Block(BlockReason::Tracker)
        );
        assert_eq!(
            decide(&policy, ResourceKind::Fetch, tracker),
            Decision::Block(BlockReason::Tracker)
        );
        assert_eq!(decide(&policy, ResourceKind::Document, tracker), Decision::Fetch);
        let open = ResourcePolicy {
            block_trackers: false,
            ..ResourcePolicy::default()
        };
        assert_eq!(decide(&open, ResourceKind::Script, tracker), Decision::Fetch);
    }

    #[test]
    fn the_policy_can_be_widened_and_other_schemes_never_pass() {
        let wide = ResourcePolicy {
            images: true,
            fonts: true,
            media: true,
            ..ResourcePolicy::default()
        };
        assert_eq!(
            decide(&wide, ResourceKind::Image, "https://example.com/a.png"),
            Decision::Fetch
        );
        assert_eq!(
            decide(&wide, ResourceKind::Font, "https://example.com/a.woff2"),
            Decision::Fetch
        );
        for url in [
            "file:///etc/passwd",
            "ftp://example.com/x",
            "data:text/css,a{}",
            "javascript:alert(1)",
        ] {
            assert_eq!(
                decide(&wide, ResourceKind::Document, url),
                Decision::Block(BlockReason::Scheme),
                "{url}"
            );
        }
        let no_css = ResourcePolicy {
            stylesheets: false,
            ..ResourcePolicy::default()
        };
        assert_eq!(
            decide(&no_css, ResourceKind::Stylesheet, "https://example.com/a.css"),
            Decision::Block(BlockReason::Kind(ResourceKind::Stylesheet))
        );
    }

    #[test]
    fn reasons_read_as_sentences() {
        assert_eq!(
            BlockReason::Kind(ResourceKind::Image).to_string(),
            "image resources are not loaded"
        );
        assert_eq!(BlockReason::Tracker.to_string(), "the host is on the tracker blocklist");
    }
}
