package com.rustplorer.browser

import android.net.Uri
import java.net.URLEncoder

object AdBlockEngine {
    private val blockedDomains: Set<String> = setOf(
        "doubleclick.net",
        "googlesyndication.com",
        "googleadservices.com",
        "google-analytics.com",
        "googletagmanager.com",
        "googletagservices.com",
        "adservice.google.com",
        "pagead2.googlesyndication.com",
        "connect.facebook.net",
        "pixel.facebook.com",
        "an.facebook.com",
        "ads.twitter.com",
        "analytics.twitter.com",
        "ads-api.twitter.com",
        "bat.bing.com",
        "ads.linkedin.com",
        "px.ads.linkedin.com",
        "analytics.tiktok.com",
        "ads.tiktok.com",
        "sc-static.net",
        "tr.snapchat.com",
        "scorecardresearch.com",
        "quantserve.com",
        "taboola.com",
        "outbrain.com",
        "criteo.com",
        "criteo.net",
        "pubmatic.com",
        "rubiconproject.com",
        "openx.net",
        "adnxs.com",
        "advertising.com",
        "amazon-adsystem.com",
        "moatads.com",
        "hotjar.com",
        "mixpanel.com",
        "segment.io",
        "segment.com",
        "amplitude.com",
        "fullstory.com",
        "clarity.ms",
        "newrelic.com",
        "nr-data.net",
        "sentry.io",
        "bugsnag.com",
        "branch.io",
        "app.link",
        "omtrdc.net",
        "demdex.net",
        "2mdn.net",
        "adform.net",
        "casalemedia.com",
        "smartadserver.com",
        "yieldmo.com",
        "mediavine.com",
        "adroll.com",
        "zedo.com",
        "revcontent.com",
        "mgid.com",
        "chartbeat.com",
        "optimizely.com",
        "crazyegg.com",
        "mouseflow.com"
    )

    private val trackingParams: Set<String> = setOf(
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
        "mkt_tok"
    )

    fun shouldBlock(requestUrl: String, pageHost: String): Boolean {
        val uri = runCatching { Uri.parse(requestUrl) }.getOrNull() ?: return false
        val host = uri.host?.lowercase() ?: return false
        if (pageHost.isNotEmpty() && (host == pageHost || host.endsWith(".$pageHost"))) {
            return false
        }
        if (blockedDomains.contains(host)) return true
        val parts = host.split('.')
        for (i in 1 until parts.size - 1) {
            val suffix = parts.subList(i, parts.size).joinToString(".")
            if (blockedDomains.contains(suffix)) return true
        }
        val lower = requestUrl.lowercase()
        return lower.contains("/pagead/") || lower.contains("/ads/telemetry") || lower.contains("/pixel.gif?")
    }

    fun stripTrackingParams(rawUrl: String): String {
        val trimmed = rawUrl.trim()
        val low = trimmed.lowercase()
        if (!low.startsWith("http://") && !low.startsWith("https://")) return rawUrl
        val uri = runCatching { Uri.parse(trimmed) }.getOrNull() ?: return rawUrl
        if (uri.queryParameterNames.isEmpty()) return rawUrl
        var stripped = false
        val builder = uri.buildUpon().clearQuery()
        for (key in uri.queryParameterNames) {
            if (trackingParams.contains(key.lowercase())) {
                stripped = true
            } else {
                for (v in uri.getQueryParameters(key)) {
                    builder.appendQueryParameter(key, v)
                }
            }
        }
        return if (stripped) builder.build().toString() else rawUrl
    }

    fun resolveInput(raw: String): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return "https://duckduckgo.com"
        val low = trimmed.lowercase()

        when {
            low.startsWith("@yt ") -> {
                val q = URLEncoder.encode(trimmed.substring(4).trim(), "UTF-8")
                return "https://www.youtube.com/results?search_query=$q"
            }
            low.startsWith("@gh ") -> {
                val q = URLEncoder.encode(trimmed.substring(4).trim(), "UTF-8")
                return "https://github.com/search?q=$q"
            }
            low.startsWith("@w ") -> {
                val q = URLEncoder.encode(trimmed.substring(3).trim(), "UTF-8")
                return "https://en.wikipedia.org/wiki/Special:Search?search=$q"
            }
            low.startsWith("@g ") -> {
                val q = URLEncoder.encode(trimmed.substring(3).trim(), "UTF-8")
                return "https://www.google.com/search?q=$q"
            }
        }

        if (low.startsWith("http://") || low.startsWith("https://")) {
            return stripTrackingParams(trimmed)
        }

        if (!trimmed.contains(' ') && (trimmed.contains('.') || low.startsWith("localhost"))) {
            val scheme = if (low.startsWith("localhost") || low.startsWith("127.") || low.startsWith("192.168.")) {
                "http://"
            } else {
                "https://"
            }
            return stripTrackingParams("$scheme$trimmed")
        }

        val q = URLEncoder.encode(trimmed, "UTF-8")
        return "https://duckduckgo.com/?q=$q"
    }
}
