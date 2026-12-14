use std::collections::HashSet;
use std::path::Path;
use url::Url;

/// Curated built-in EasyList-style tracker & ad ruleset.
const BUILTIN_RULES: &str = r#"
! Rustplorer Built-in Privacy & Tracker Protection List
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^
||googletagservices.com^
||adservice.google.com^
||pagead2.googlesyndication.com^
||connect.facebook.net^
||pixel.facebook.com^
||an.facebook.com^
||ads.twitter.com^
||analytics.twitter.com^
||ads-api.twitter.com^
||bat.bing.com^
||ads.linkedin.com^
||px.ads.linkedin.com^
||analytics.tiktok.com^
||ads.tiktok.com^
||sc-static.net^
||tr.snapchat.com^
||scorecardresearch.com^
||quantserve.com^
||taboola.com^
||outbrain.com^
||criteo.com^
||criteo.net^
||pubmatic.com^
||rubiconproject.com^
||openx.net^
||adnxs.com^
||advertising.com^
||amazon-adsystem.com^
||moatads.com^
||hotjar.com^
||mixpanel.com^
||segment.io^
||segment.com^
||amplitude.com^
||fullstory.com^
||clarity.ms^
||newrelic.com^
||nr-data.net^
||sentry.io^
||bugsnag.com^
||branch.io^
||app.link^
||omtrdc.net^
||demdex.net^
||2mdn.net^
||adform.net^
||casalemedia.com^
||smartadserver.com^
||yieldmo.com^
||mediavine.com^
||adroll.com^
||zedo.com^
||revcontent.com^
||mgid.com^
||chartbeat.com^
||optimizely.com^
||crazyegg.com^
||mouseflow.com^
/pagead/
/ads/telemetry
/pixel.gif?
"#;

#[derive(Debug, Clone)]
enum RuleKind {
    Domain(String),
    UrlPrefix(String),
    Substring(String),
}

#[inline]
fn host_matches_domain(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// Checks in O(labels) with zero heap allocations whether `host` or any parent domain is in `set`.
#[inline]
fn any_domain_suffix_in(set: &HashSet<String>, host: &str) -> bool {
    if host.is_empty() || set.is_empty() {
        return false;
    }
    if set.contains(host) {
        return true;
    }
    for (idx, _) in host.match_indices('.') {
        if set.contains(&host[idx + 1..]) {
            return true;
        }
    }
    false
}

impl RuleKind {
    fn matches(&self, full_url: &str, host: &str) -> bool {
        match self {
            RuleKind::Domain(domain) => host_matches_domain(host, domain),
            RuleKind::UrlPrefix(prefix) => full_url.starts_with(prefix),
            RuleKind::Substring(sub) => full_url.contains(sub),
        }
    }
}

/// EasyList-compatible content & tracker blocker.
#[derive(Debug, Clone)]
pub struct AdBlocker {
    non_domain_block_rules: Vec<RuleKind>,
    non_domain_exception_rules: Vec<RuleKind>,
    blocked_domains: HashSet<String>,
    exception_domains: HashSet<String>,
    blocked_domains_json: String,
}

impl Default for AdBlocker {
    fn default() -> Self {
        Self::new()
    }
}

impl AdBlocker {
    pub fn new() -> Self {
        let mut engine = Self {
            non_domain_block_rules: Vec::new(),
            non_domain_exception_rules: Vec::new(),
            blocked_domains: HashSet::new(),
            exception_domains: HashSet::new(),
            blocked_domains_json: "[]".to_string(),
        };
        engine.parse_rules(BUILTIN_RULES);
        engine
    }

    /// Loads additional `.txt` EasyList filter files from `filters_dir`.
    pub fn load_custom_filters(&mut self, filters_dir: &Path) {
        let Ok(entries) = std::fs::read_dir(filters_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("txt") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    self.parse_rules(&content);
                }
            }
        }
    }

    /// Parses EasyList-style rules (`||domain^`, `@@||exception^`, `|prefix`, substring, `!` comments).
    pub fn parse_rules(&mut self, rules_text: &str) {
        for raw_line in rules_text.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with('!')
                || line.starts_with('[')
                || line.contains("##")
                || line.contains("#@#")
            {
                continue;
            }

            if let Some(exc) = line.strip_prefix("@@") {
                if let Some(rule) = Self::parse_single_rule(exc) {
                    match rule {
                        RuleKind::Domain(dom) => {
                            self.exception_domains.insert(dom);
                        }
                        other => self.non_domain_exception_rules.push(other),
                    }
                }
            } else if let Some(rule) = Self::parse_single_rule(line) {
                match rule {
                    RuleKind::Domain(dom) => {
                        self.blocked_domains.insert(dom);
                    }
                    other => self.non_domain_block_rules.push(other),
                }
            }
        }
        let sorted = self.blocked_domains_list();
        self.blocked_domains_json = serde_json::to_string(&sorted).unwrap_or_else(|_| "[]".into());
    }

    fn parse_single_rule(raw: &str) -> Option<RuleKind> {
        // Strip trailing EasyList options like `$third-party,script`
        let pattern = raw.split('$').next().unwrap_or(raw).trim();
        if pattern.is_empty() {
            return None;
        }

        if let Some(rest) = pattern.strip_prefix("||") {
            let clean = rest
                .trim_end_matches('^')
                .split('/')
                .next()
                .unwrap_or(rest)
                .trim_end_matches('^')
                .to_ascii_lowercase();
            if !clean.is_empty() && !clean.contains('*') {
                return Some(RuleKind::Domain(clean));
            }
            let normalized = rest.replace('^', "").to_ascii_lowercase();
            if !normalized.is_empty() {
                return Some(RuleKind::Substring(normalized));
            }
            return None;
        }

        if let Some(rest) = pattern.strip_prefix('|') {
            let clean = rest.trim_end_matches('^').to_ascii_lowercase();
            if !clean.is_empty() {
                return Some(RuleKind::UrlPrefix(clean));
            }
            return None;
        }

        let clean = pattern.trim_matches('*').to_ascii_lowercase();
        if clean.len() >= 4 {
            Some(RuleKind::Substring(clean))
        } else {
            None
        }
    }

    /// Determines whether `request_url` should be blocked on `page_host`.
    pub fn should_block(
        &self,
        request_url: &str,
        page_host: &str,
        is_whitelisted: bool,
    ) -> bool {
        if is_whitelisted {
            return false;
        }
        if (request_url.len() >= 6 && request_url[..6].eq_ignore_ascii_case("about:"))
            || (request_url.len() >= 13
                && request_url[..13].eq_ignore_ascii_case("rustplorer://"))
            || (request_url.len() >= 5 && request_url[..5].eq_ignore_ascii_case("data:"))
            || (request_url.len() >= 5 && request_url[..5].eq_ignore_ascii_case("blob:"))
            || (request_url.len() >= 5 && request_url[..5].eq_ignore_ascii_case("file:"))
        {
            return false;
        }
        let lower_url = request_url.to_ascii_lowercase();

        let req_host = Url::parse(&lower_url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_string()))
            .unwrap_or_default();

        // Never block top-level navigation to the same domain unless explicitly matched as an ad path.
        if any_domain_suffix_in(&self.exception_domains, &req_host)
            || self
                .non_domain_exception_rules
                .iter()
                .any(|r| r.matches(&lower_url, &req_host))
        {
            return false;
        }

        // Do not block first-party host (or parent/subdomain) itself if user navigated directly there unless subpath matched.
        let is_same_site = !page_host.is_empty()
            && !req_host.is_empty()
            && (host_matches_domain(&req_host, page_host)
                || host_matches_domain(page_host, &req_host));

        if !is_same_site && any_domain_suffix_in(&self.blocked_domains, &req_host) {
            return true;
        }

        self.non_domain_block_rules
            .iter()
            .any(|rule| rule.matches(&lower_url, &req_host))
    }

    /// Exports domain list for fast in-page JS `fetch`/`XHR`/`sendBeacon` interception.
    pub fn blocked_domains_list(&self) -> Vec<String> {
        let mut list: Vec<String> = self.blocked_domains.iter().cloned().collect();
        list.sort();
        list
    }

    /// Returns cached sorted JSON array of blocked domains (avoids per-tab sort + serialization).
    pub fn blocked_domains_json(&self) -> &str {
        &self.blocked_domains_json
    }

    pub fn rule_count(&self) -> usize {
        self.blocked_domains.len() + self.non_domain_block_rules.len()
    }
}

const TRACKING_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "fbclid",
    "gclid",
    "dclid",
    "msclkid",
    "yclid",
    "mc_eid",
    "mc_cid",
    "igshid",
    "si",
    "ref_src",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
];

/// Strips common cross-site tracking parameters (ClearURLs-style) from HTTP/HTTPS URLs.
pub fn strip_tracking_params(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return raw_url.to_string();
    }
    let Ok(mut parsed) = Url::parse(trimmed) else {
        return raw_url.to_string();
    };
    if parsed.query().is_none() {
        return raw_url.to_string();
    }

    let has_tracker = parsed
        .query_pairs()
        .any(|(k, _)| TRACKING_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(&k)));
    if !has_tracker {
        return raw_url.to_string();
    }

    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| !TRACKING_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(k)))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut ser = parsed.query_pairs_mut();
        ser.clear();
        for (k, v) in &kept {
            ser.append_pair(k, v);
        }
        drop(ser);
    }
    parsed.to_string()
}
