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

impl RuleKind {
    fn matches(&self, full_url: &str, host: &str) -> bool {
        match self {
            RuleKind::Domain(domain) => {
                host == domain || host.ends_with(&format!(".{domain}"))
            }
            RuleKind::UrlPrefix(prefix) => full_url.starts_with(prefix),
            RuleKind::Substring(sub) => full_url.contains(sub),
        }
    }
}

/// EasyList-compatible content & tracker blocker.
#[derive(Debug, Clone)]
pub struct AdBlocker {
    block_rules: Vec<RuleKind>,
    exception_rules: Vec<RuleKind>,
    blocked_domains: HashSet<String>,
}

impl Default for AdBlocker {
    fn default() -> Self {
        Self::new()
    }
}

impl AdBlocker {
    pub fn new() -> Self {
        let mut engine = Self {
            block_rules: Vec::new(),
            exception_rules: Vec::new(),
            blocked_domains: HashSet::new(),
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
                    self.exception_rules.push(rule);
                }
            } else if let Some(rule) = Self::parse_single_rule(line) {
                if let RuleKind::Domain(ref dom) = rule {
                    self.blocked_domains.insert(dom.clone());
                }
                self.block_rules.push(rule);
            }
        }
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
        let lower_url = request_url.to_ascii_lowercase();
        if lower_url.starts_with("about:") || lower_url.starts_with("rustplorer://") {
            return false;
        }

        let req_host = Url::parse(&lower_url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_string()))
            .unwrap_or_default();

        // Never block top-level navigation to the same domain unless explicitly matched as an ad path.
        if self
            .exception_rules
            .iter()
            .any(|r| r.matches(&lower_url, &req_host))
        {
            return false;
        }

        // Do not block first-party host root itself if user navigated directly there unless subpath matched.
        let is_same_site = !page_host.is_empty()
            && !req_host.is_empty()
            && (req_host == page_host || req_host.ends_with(&format!(".{page_host}")));

        for rule in &self.block_rules {
            if let RuleKind::Domain(_) = rule {
                if is_same_site {
                    continue;
                }
            }
            if rule.matches(&lower_url, &req_host) {
                return true;
            }
        }
        false
    }

    /// Exports domain list for fast in-page JS `fetch`/`XHR`/`sendBeacon` interception.
    pub fn blocked_domains_list(&self) -> Vec<String> {
        let mut list: Vec<String> = self.blocked_domains.iter().cloned().collect();
        list.sort();
        list
    }

    pub fn rule_count(&self) -> usize {
        self.block_rules.len()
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

    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_ascii_lowercase();
            !TRACKING_PARAMS.iter().any(|p| *p == kl)
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    if kept.len() == parsed.query_pairs().count() {
        return raw_url.to_string();
    }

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
