package io.github.qwlp.rustzone

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.webkit.CookieManager
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONObject

/**
 * Shared JS helpers for Brightspace SSO, DMU IdP (`idpedir.dmu.ac.uk`) credential autofill, and
 * Microsoft Entra ID (`login.microsoftonline.com`) email/password/tile/KMSI/MFA handling, plus
 * an offscreen silent WebView re-authentication runner.
 */
object WebAuthAutomation {

    fun shortUsername(raw: String): String {
        val trimmed = raw.trim()
        val at = trimmed.indexOf('@')
        return if (at > 0) trimmed.substring(0, at) else trimmed
    }

    fun microsoftUpn(raw: String): String {
        val trimmed = raw.trim()
        return if (trimmed.contains('@')) trimmed else "$trimmed@my365.dmu.ac.uk"
    }

    const val LZ_LOGIN_SSO_JS: String = """
        (() => {
            if (document.readyState === 'loading') return 'loading';
            const link = document.querySelector('a[href*="saml"], a[href*="shibboleth"], a[href*="microsoftonline"], a[href*="idpedir"], .d2l-login-saml a, .d2l-login-saml button');
            if (link) { link.click(); return 'clicked'; }
            return 'none';
        })()
    """

    fun buildIdpAutofillJs(creds: CredentialStore.Credentials): String {
        val userJson = JSONObject.quote(shortUsername(creds.username))
        val passJson = JSONObject.quote(creds.password)
        return """
            (() => {
                if (location.origin !== 'https://idpedir.dmu.ac.uk') return 'wrong-origin';
                if (document.readyState === 'loading') return 'loading';
                const u = document.querySelector('#Ecom_User_ID, input[name="Ecom_User_ID"]');
                const p = document.querySelector('#Ecom_Password, input[name="Ecom_Password"]');
                if (!u || !p) return 'no-form';
                if (typeof window.submitForm !== 'function' && document.readyState !== 'complete') return 'loading';
                const setVal = (el, v) => {
                    el.focus();
                    el.value = v;
                    el.dispatchEvent(new Event('input', { bubbles: true }));
                    el.dispatchEvent(new Event('change', { bubbles: true }));
                };
                setVal(u, $userJson);
                setVal(p, $passJson);
                // #loginButton2 is a <span> bound late by jQuery, so call its handler directly.
                if (typeof window.submitForm === 'function') { window.submitForm(); return 'submitted'; }
                const btn = document.querySelector('input[type="submit"], button[type="submit"], #loginButton2, .btn-primary');
                if (btn) { btn.click(); return 'submitted'; }
                const form = u.form || document.querySelector('#IDPLogin') || document.forms[0];
                if (form) { form.submit(); return 'submitted'; }
                return 'no-submit';
            })()
        """.trimIndent()
    }

    const val IDP_CHECK_ERROR_JS: String = """
        (() => {
            if (document.readyState === 'loading') return 'waiting';
            const text = (document.body && document.body.innerText || '').toLowerCase();
            const hasError = text.includes('failed') || text.includes('invalid') || text.includes('incorrect') || text.includes('denied') || text.includes('locked');
            const p = document.querySelector('#Ecom_Password, input[name="Ecom_Password"]');
            if (hasError && p) return 'invalid';
            return 'waiting';
        })()
    """

    fun buildMicrosoftStepJs(
        clickKmsi: Boolean,
        clickTile: Boolean,
        fillEmail: Boolean,
        fillPass: Boolean,
        creds: CredentialStore.Credentials?,
    ): String {
        val hintJson = JSONObject.quote(creds?.let { shortUsername(it.username) }.orEmpty())
        val upnJson = JSONObject.quote(creds?.let { microsoftUpn(it.username) }.orEmpty())
        val passJson = JSONObject.quote(creds?.password.orEmpty())
        return """
            (() => {
                if (location.origin !== 'https://login.microsoftonline.com') return 'wrong-origin';
                if (document.readyState === 'loading') return 'loading';
                // Only what the user could see counts: these pages keep hidden templates and scripts.
                // Box sizes are unreliable in an offscreen WebView, so check for rendered boxes.
                const isVisible = el => {
                    if (!el || el.getClientRects().length === 0) return false;
                    const s = window.getComputedStyle(el);
                    return s.visibility !== 'hidden' && s.opacity !== '0';
                };
                const shown = sel => isVisible(document.querySelector(sel));
                const lower = (document.body && document.body.innerText || '').toLowerCase();
                const yesBtn = document.querySelector('#idSIButton9');

                // 1. MFA. An Authenticator request can be approved without touching this page.
                if (shown('#idDiv_SAASTO_Title') || shown('#idDiv_SAASDS_Title')) return 'mfa';
                if (shown('#idRichContext_DisplaySign') || shown('#idDiv_SAOTCAS_Title')) {
                    const number = document.querySelector('#idRichContext_DisplaySign');
                    const digits = isVisible(number) ? number.innerText.replace(/[^0-9]/g, '') : '';
                    return 'mfa-push:' + digits;
                }
                const heading = Array.from(document.querySelectorAll('#loginHeader, h1, [role="heading"]'))
                    .filter(isVisible).map(el => (el.innerText || '').toLowerCase()).join(' ');
                if (shown('#idTxtBx_SAOTCC_OTC') || shown('#idDiv_SAOTCS_Title') || shown('#idDiv_SAOTCC_Description') ||
                    heading.includes('approve sign in') || heading.includes('enter code') || heading.includes('verify your identity')) {
                    return 'mfa';
                }

                // 2. "Stay signed in?" (KMSI) prompt — always accept so MFA stays remembered.
                const kmsiBox = document.querySelector('#KmsiCheckboxField');
                if ($clickKmsi && isVisible(yesBtn) && (isVisible(kmsiBox) || lower.includes('stay signed in'))) {
                    if (isVisible(kmsiBox) && !kmsiBox.checked) kmsiBox.click();
                    yesBtn.click();
                    return 'kmsi-clicked';
                }

                // 3. Account picker tile (match saved username, or auto-pick the sole signed-in tile).
                if ($clickTile) {
                    const tiles = Array.from(document.querySelectorAll('.table[role="button"], div.tile[data-test-id], [data-test-id][role="button"], .tile-container [role="button"]'))
                        .filter(t => t.id !== 'otherTile' && !(t.innerText || '').toLowerCase().includes('use another account') && isVisible(t));
                    const hint = ($hintJson).toLowerCase();
                    let match = hint ? tiles.find(t => (t.innerText || '').toLowerCase().includes(hint)) : null;
                    if (!match && tiles.length === 1) {
                        match = tiles[0];
                    }
                    if (match) { match.click(); return 'tile-clicked'; }
                }

                // 4. Microsoft email / UPN input (#i0116)
                if ($fillEmail && isVisible(yesBtn)) {
                    const email = document.querySelector('#i0116, input[name="loginfmt"]');
                    if (isVisible(email)) {
                        email.focus();
                        email.value = $upnJson;
                        email.dispatchEvent(new Event('input', { bubbles: true }));
                        email.dispatchEvent(new Event('change', { bubbles: true }));
                        yesBtn.click();
                        return 'email-submitted';
                    }
                }

                // 5. Microsoft password input (#i0118)
                if ($fillPass && isVisible(yesBtn)) {
                    const pass = document.querySelector('#i0118, input[name="passwd"]');
                    if (isVisible(pass)) {
                        pass.focus();
                        pass.value = $passJson;
                        pass.dispatchEvent(new Event('input', { bubbles: true }));
                        pass.dispatchEvent(new Event('change', { bubbles: true }));
                        yesBtn.click();
                        return 'pass-submitted';
                    }
                }

                if (shown('#passwordError')) return 'ms-invalid';
                return 'waiting';
            })()
        """.trimIndent()
    }

    fun decodeEvalResult(raw: String?): String {
        if (raw == null) return ""
        val trimmed = raw.trim()
        if (trimmed.length >= 2 && trimmed.startsWith("\"") && trimmed.endsWith("\"")) {
            return trimmed.substring(1, trimmed.length - 1)
        }
        return trimmed
    }

    fun isLearningZoneAuthenticatedUrl(url: String, host: String): Boolean {
        val uri = Uri.parse(url)
        if (uri.scheme != "https" || !uri.host.equals(host, true) || uri.port !in listOf(-1, 443)) return false
        val lower = uri.path.orEmpty().lowercase()
        return !lower.contains("/d2l/login") &&
            !lower.contains("shibboleth") &&
            !lower.contains("saml")
    }

    fun readLearningZoneCookie(origin: String): String? {
        val cm = CookieManager.getInstance()
        val raw = cm.getCookie(origin).orEmpty().trim()
        return if (raw.contains("d2lSessionVal=") && raw.contains("d2lSecureSessionVal=")) {
            raw
        } else {
            null
        }
    }

    /**
     * Expires only Brightspace's stale session cookies on `learningzone.dmu.ac.uk` while keeping
     * Microsoft Entra ID and DMU IdP persistent cookies intact so silent SSO cleanly mints a fresh session.
     */
    fun clearStaleLearningZoneSessionCookies(origin: String, done: () -> Unit) {
        val cm = CookieManager.getInstance()
        cm.setCookie(origin, "d2lSessionVal=; Max-Age=0; Path=/; Secure") {
            cm.setCookie(origin, "d2lSecureSessionVal=; Max-Age=0; Path=/; Secure") {
                RustZoneBridge.io.execute { cm.flush() }
                done()
            }
        }
    }

    /** How long a silent sign-in waits for an Authenticator approval. */
    private const val MFA_WAIT_MS = 90_000L

    private val running = java.util.concurrent.atomic.AtomicBoolean()
    private var cancel: (() -> Unit)? = null
    fun cancelSilent() { cancel?.invoke() }

    /**
     * Runs a headless/offscreen WebView on the main looper to silently refresh LearningZone cookies
     * using persisted Microsoft "Stay signed in?" cookies and/or Android Keystore credentials.
     */
    @SuppressLint("SetJavaScriptEnabled")
    fun runSilentLogin(
        context: Context,
        startUrl: String,
        useSaved: Boolean,
        supplied: String,
        waitForMfa: Boolean,
        onMfa: (code: String) -> Unit,
        onResult: (status: String, cookieHeader: String) -> Unit,
    ) {
        val handler = Handler(Looper.getMainLooper())
        val lzHost = requireNotNull(Uri.parse(startUrl).host).lowercase()
        val origin = "https://$lzHost"
        if (!running.compareAndSet(false, true)) { onResult("needs_interactive", ""); return }
        RustZoneBridge.io.execute {
            val creds = CredentialStore.parse(supplied)
                ?: if (useSaved) CredentialStore.loadParsed(context) else null
            handler.post {
            var finished = false
            var clickedLzSso = false
            var submittedIdp = false
            var submittedAtMs = 0L
            var submittedMsEmail = false
            var submittedMsPass = false
            var idpSeenWithoutCredsAtMs = 0L
            var clickedKmsi = false
            var visitedIdp = false
            var mfaSinceMs = 0L
            var mfaCode: String? = null
            var clickedTile = false
            var lastUrl = ""
            val startedAtMs = SystemClock.uptimeMillis()

            // Clear stale Brightspace cookies BEFORE loading startUrl so we never immediately
            // return an expired cookie before SSO redirects finish.
            val staleCookie = readLearningZoneCookie(origin)

            lateinit var webView: WebView
            lateinit var pollRunnable: Runnable

            fun finish(status: String, cookie: String = "") {
                if (finished) return
                finished = true
                handler.removeCallbacks(pollRunnable)
                try {
                    webView.stopLoading()
                    webView.webViewClient = WebViewClient()
                    webView.destroy()
                } catch (_: Throwable) {
                }
                cancel = null
                running.set(false)
                if (cookie.isNotEmpty()) RustZoneBridge.io.execute { CookieManager.getInstance().flush() }
                onResult(status, cookie)
            }

            try {
                webView = WebView(context).apply {
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    settings.useWideViewPort = true
                    settings.loadWithOverviewMode = true
                    settings.setSupportMultipleWindows(false)
                    // Never attached to a window, so give the page a real size to lay out in.
                    layout(0, 0, 1080, 1920)
                }
                val cm = CookieManager.getInstance()
                cm.setAcceptCookie(true)
                cm.setAcceptThirdPartyCookies(webView, true)
            } catch (_: Throwable) {
                running.set(false)
                onResult("needs_interactive", "")
                return@post
            }

            fun inspectCurrentPage(url: String, fromPageFinished: Boolean) {
                if (finished || url.isEmpty()) return
                lastUrl = url
                if (isLearningZoneAuthenticatedUrl(url, lzHost)) {
                    readLearningZoneCookie(origin)?.let { cookie ->
                        if (cookie != staleCookie || fromPageFinished) {
                            finish("ok", cookie)
                            return
                        }
                    }
                }
                val uri = try {
                    Uri.parse(url)
                } catch (_: Throwable) {
                    null
                }
                if (uri?.scheme != "https" || uri.port !in listOf(-1, 443) || webView.url != url) return
                val host = uri.host?.lowercase().orEmpty()
                val path = uri?.path?.lowercase().orEmpty()

                if (host == lzHost && path.contains("/d2l/login") && !clickedLzSso) {
                    webView.evaluateJavascript(LZ_LOGIN_SSO_JS) { res ->
                        if (!finished && decodeEvalResult(res) == "clicked") {
                            clickedLzSso = true
                        }
                    }
                    return
                }

                if (host == "idpedir.dmu.ac.uk") {
                    visitedIdp = true
                    val c = creds
                    if (c == null) {
                        val now = SystemClock.uptimeMillis()
                        if (idpSeenWithoutCredsAtMs == 0L) {
                            idpSeenWithoutCredsAtMs = now
                        } else if (now - idpSeenWithoutCredsAtMs > 1800L) {
                            finish("no_credentials")
                        }
                        return
                    }
                    if (!submittedIdp) {
                        webView.evaluateJavascript(buildIdpAutofillJs(c)) { res ->
                            if (!finished && decodeEvalResult(res) == "submitted") {
                                submittedIdp = true
                                submittedAtMs = SystemClock.uptimeMillis()
                            }
                        }
                    } else if (SystemClock.uptimeMillis() - submittedAtMs > 2500L) {
                        webView.evaluateJavascript(IDP_CHECK_ERROR_JS) { res ->
                            if (!finished && decodeEvalResult(res) == "invalid") {
                                finish("invalid_credentials")
                            }
                        }
                    }
                } else if (host == "login.microsoftonline.com") {
                    val js = buildMicrosoftStepJs(
                        clickKmsi = !clickedKmsi,
                        clickTile = !visitedIdp && !clickedTile,
                        fillEmail = !visitedIdp && !submittedMsEmail && creds != null,
                        fillPass = !visitedIdp && !submittedMsPass && creds != null,
                        creds = creds,
                    )
                    webView.evaluateJavascript(js) { res ->
                        if (finished) return@evaluateJavascript
                        val step = decodeEvalResult(res)
                        if (step.startsWith("mfa-push:")) {
                            val now = SystemClock.uptimeMillis()
                            if (mfaSinceMs == 0L) mfaSinceMs = now
                            if (!waitForMfa || now - mfaSinceMs > MFA_WAIT_MS) {
                                finish("mfa")
                                return@evaluateJavascript
                            }
                            val code = step.removePrefix("mfa-push:")
                            if (code != mfaCode) {
                                mfaCode = code
                                onMfa(code)
                            }
                            return@evaluateJavascript
                        }
                        when (step) {
                            "kmsi-clicked" -> clickedKmsi = true
                            "tile-clicked" -> clickedTile = true
                            "email-submitted" -> submittedMsEmail = true
                            "pass-submitted" -> submittedMsPass = true
                            "ms-invalid" -> if (submittedMsPass) finish("invalid_credentials")
                            "mfa" -> finish("mfa")
                        }
                    }
                }
            }

            pollRunnable = object : Runnable {
                override fun run() {
                    if (finished) return
                    val now = SystemClock.uptimeMillis()
                    // Leave time for the redirects that follow an approval.
                    val timedOut = if (mfaSinceMs != 0L) {
                        now - mfaSinceMs > MFA_WAIT_MS + 30_000L
                    } else {
                        now - startedAtMs > 42_000L
                    }
                    if (timedOut) {
                        finish("timeout")
                        return
                    }
                    val curUrl = webView.url ?: lastUrl
                    inspectCurrentPage(curUrl, fromPageFinished = false)
                    if (!finished) {
                        handler.postDelayed(this, 400L)
                    }
                }
            }

            webView.webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView?,
                    request: WebResourceRequest?,
                ): Boolean {
                    val u = request?.url?.toString() ?: return false
                    inspectCurrentPage(u, fromPageFinished = false)
                    return false
                }

                override fun onPageFinished(view: WebView?, url: String?) {
                    super.onPageFinished(view, url)
                    if (url != null) {
                        inspectCurrentPage(url, fromPageFinished = true)
                    }
                }

                override fun onReceivedError(
                    view: WebView?,
                    request: WebResourceRequest?,
                    error: WebResourceError?,
                ) {
                    if (request?.isForMainFrame == true) {
                        val offline = when (error?.errorCode) {
                            WebViewClient.ERROR_HOST_LOOKUP,
                            WebViewClient.ERROR_CONNECT,
                            WebViewClient.ERROR_TIMEOUT,
                            WebViewClient.ERROR_IO -> true
                            else -> false
                        }
                        finish(if (offline) "offline" else "needs_interactive")
                    }
                }
            }

            cancel = { finish("needs_interactive") }
            clearStaleLearningZoneSessionCookies(origin) {
                if (!finished) {
                    handler.postDelayed(pollRunnable, 500L)
                    webView.loadUrl(startUrl)
                }
            }
            }
        }
    }
}
