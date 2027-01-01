package io.github.qwlp.rustzone

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.Settings
import android.webkit.CookieManager
import android.webkit.MimeTypeMap
import java.io.File
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicInteger

/**
 * JNI bridge between Rust (`src/android_bridge.rs`) and Android platform services.
 */
class RustZoneBridge private constructor(private val appContext: Context) {

    @Volatile
    private var activityRef: WeakReference<RustZoneActivity> = WeakReference(null)

    private fun updateActivity(activity: RustZoneActivity) {
        activityRef = WeakReference(activity)
    }

    fun appIcon(ext: String): ByteArray? {
        val intent = if (ext == "link") {
            Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org"))
        } else {
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: return null
            val uri = RustZoneFileProvider.uriForFile(File(appContext.cacheDir, "resource.$ext"))
            Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime)
        }
        val pm = appContext.packageManager
        val resolved = intent.resolveActivity(pm) ?: return null
        // The system chooser is not a default application.
        if (resolved.packageName == "android") return null
        val icon = pm.getApplicationIcon(resolved.packageName)
        val bitmap = android.graphics.Bitmap.createBitmap(96, 96, android.graphics.Bitmap.Config.ARGB_8888)
        return try {
            icon.setBounds(0, 0, 96, 96)
            icon.draw(android.graphics.Canvas(bitmap))
            java.io.ByteArrayOutputStream().use {
                bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
                it.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }
    }

    /** Opens an external URL or local file via an Android VIEW intent. */
    fun openTarget(target: String): Boolean {
        val context: Context = activityRef.get() ?: appContext
        return try {
            val intent = if (target.startsWith("http://") || target.startsWith("https://")) {
                Intent(Intent.ACTION_VIEW, Uri.parse(target))
            } else {
                val file = File(target)
                val uri = RustZoneFileProvider.uriForFile(file)
                val ext = file.extension.lowercase()
                if (ext == "apk") {
                    if (Build.VERSION.SDK_INT >= 26 && !context.packageManager.canRequestPackageInstalls()) {
                        val settingsIntent = Intent(
                            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                            Uri.parse("package:${context.packageName}"),
                        ).apply {
                            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        }
                        pendingApk = target
                        appContext.getSharedPreferences("rustzone_updater", Context.MODE_PRIVATE)
                            .edit().putString("pending_apk", target).apply()
                        context.startActivity(settingsIntent)
                        return true
                    }
                    Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, "application/vnd.android.package-archive")
                        clipData = ClipData.newRawUri("apk", uri)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                } else {
                    val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "*/*"
                    Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, mime)
                        clipData = ClipData.newRawUri("file", uri)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                }
            }
            if (context !is RustZoneActivity) {
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
            true
        } catch (_: ActivityNotFoundException) {
            false
        } catch (_: SecurityException) {
            false
        } catch (_: Throwable) {
            false
        }
    }

    /** Launches [WebLoginActivity] on the UI thread to sign into DMU LearningZone SSO. */
    fun launchWebLogin(startUrl: String, useSaved: Boolean, supplied: String): Boolean {
        val activity = activityRef.get() ?: return false
        activity.runOnUiThread {
            try {
                activity.startWebLogin(startUrl, useSaved, supplied)
            } catch (e: Throwable) {
                WebLoginActivity.supplied = null
                deliverWebLoginResult("", e.message ?: "Could not open sign-in screen.")
            }
        }
        return true
    }

    /** Launches silent offscreen WebView re-authentication using persisted cookies and/or Keystore credentials. */
    fun launchSilentWebLogin(
        startUrl: String,
        useSaved: Boolean,
        supplied: String,
        waitForMfa: Boolean,
    ): Boolean {
        return try {
            WebAuthAutomation.runSilentLogin(
                appContext,
                startUrl,
                useSaved,
                supplied,
                waitForMfa,
                onMfa = { code -> nativeOnMfaPrompt(code) },
            ) { status, cookie ->
                deliverSilentLoginResult(status, cookie)
            }
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Returns true if Android WebView has persisted session cookies (e.g. Microsoft KMSI). */
    fun hasWebViewProfile(origin: String): Boolean {
        return try {
            val cm = CookieManager.getInstance()
            val lz = cm.getCookie(origin).orEmpty()
            val ms = cm.getCookie("https://login.microsoftonline.com").orEmpty()
            lz.isNotBlank() || ms.isNotBlank()
        } catch (_: Throwable) {
            false
        }
    }

    fun saveCredentials(jsonPayload: String): Boolean {
        return CredentialStore.saveJson(appContext, jsonPayload)
    }

    fun loadCredentials(): String? {
        return CredentialStore.loadJson(appContext)
    }

    fun clearCredentials(): Boolean {
        return CredentialStore.clear(appContext)
    }

    fun pdfPageLayout(path: String, index: Int): String? =
        PdfRendererHelper.pageLayout(path, index)

    fun copyLocalFile(path: String) {
        val uri = RustZoneFileProvider.uriForFile(File(path))
        val clipboard = appContext.getSystemService(android.content.ClipboardManager::class.java)
        clipboard.setPrimaryClip(ClipData.newUri(appContext.contentResolver, "RustZone file", uri))
    }

    // Called from a Rust I/O worker. Copy content URIs while the clipboard grant is live.
    fun pasteLocalFiles(root: String): String {
        val clipboard = appContext.getSystemService(android.content.ClipboardManager::class.java)
        val clip = clipboard.primaryClip ?: return "[]"
        val resolver = appContext.contentResolver
        val result = org.json.JSONArray()
        var remaining = 128L * 1024 * 1024
        for (i in 0 until minOf(clip.itemCount, 16)) {
            val uri = clip.getItemAt(i).uri ?: continue
            if (uri.scheme != "content" || remaining <= 0) continue
            val dir = File(root, java.util.UUID.randomUUID().toString())
            if (!dir.mkdirs()) continue
            try {
                val column = android.provider.OpenableColumns.DISPLAY_NAME
                val raw = resolver.query(uri, arrayOf(column), null, null, null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                } ?: uri.lastPathSegment.orEmpty()
                val name = raw.substringAfterLast('/').replace('\\', '_').take(120)
                    .takeUnless { it.isBlank() || it == "." || it == ".." } ?: "attachment"
                val target = File(dir, name)
                val input = resolver.openInputStream(uri) ?: throw java.io.IOException()
                input.use { src ->
                    target.outputStream().use { dst ->
                        val buf = ByteArray(65536)
                        while (true) {
                            val n = src.read(buf)
                            if (n < 0) break
                            remaining -= n
                            if (remaining < 0) throw java.io.IOException("Clipboard limit exceeded")
                            dst.write(buf, 0, n)
                        }
                    }
                }
                result.put(target.absolutePath)
            } catch (_: Exception) {
                dir.deleteRecursively()
            }
        }
        return result.toString()
    }

    /** Inspects PDF page aspect ratios using Android's native [android.graphics.pdf.PdfRenderer]. */
    fun inspectPdfAspects(path: String): FloatArray? {
        return PdfRendererHelper.inspectAspects(path)
    }

    /** Renders a single PDF page to a direct ByteBuffer `[width_u32_le, height_u32_le, rgba...]`. */
    fun renderPdfPage(path: String, pageIndex: Int, targetWidthPx: Int): java.nio.ByteBuffer? {
        return PdfRendererHelper.renderPage(path, pageIndex, targetWidthPx)
    }

    /** Posts a best-effort Android notification (no-op if notification permission isn't granted). */
    fun sendNotification(title: String, body: String) {
        try {
            val nm = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
                ?: return
            if (Build.VERSION.SDK_INT >= 26) {
                val channel = NotificationChannel(
                    NOTIFICATION_CHANNEL_ID,
                    "RustZone Updates",
                    NotificationManager.IMPORTANCE_DEFAULT,
                )
                nm.createNotificationChannel(channel)
            }
            val builder = if (Build.VERSION.SDK_INT >= 26) {
                Notification.Builder(appContext, NOTIFICATION_CHANNEL_ID)
            } else {
                @Suppress("DEPRECATION")
                Notification.Builder(appContext)
            }
            val notif = builder
                .setContentIntent(android.app.PendingIntent.getActivity(appContext, 0,
                    Intent(appContext, RustZoneActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    android.app.PendingIntent.FLAG_UPDATE_CURRENT or android.app.PendingIntent.FLAG_IMMUTABLE))
                .setContentTitle(title)
                .setContentText(body)
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .setAutoCancel(true)
                .build()
            nm.notify(nextNotificationId.getAndIncrement(), notif)
        } catch (_: SecurityException) {
            // POST_NOTIFICATIONS not granted; ignore cleanly.
        } catch (_: Throwable) {
            // Best-effort notification.
        }
    }

    /** Stores what the home screen widgets show and redraws them. An empty payload clears it. */
    fun updateWidget(payload: String) = DeadlineWidget.store(appContext, payload)

    fun closePdfIfPath(path: String) {
        io.execute { PdfRendererHelper.closeIfPath(path) }
    }

    fun cancelLogin() {
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            WebAuthAutomation.cancelSilent()
            activityRef.get()?.cancelWebLogin()
        }
    }

    fun clearWebViewProfile(): Boolean {
        val done = java.util.concurrent.CountDownLatch(1)
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            WebAuthAutomation.cancelSilent()
            android.webkit.WebStorage.getInstance().deleteAllData()
            val manager = CookieManager.getInstance()
            manager.removeAllCookies { io.execute { try { manager.flush() } finally { done.countDown() } } }
        }
        return done.await(10, java.util.concurrent.TimeUnit.SECONDS)
    }

    fun waitingForInstallPermission() = pendingApk != null

    fun isDarkMode(): Boolean {
        val ctx: Context = activityRef.get() ?: appContext
        val mode = ctx.resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK
        return mode == android.content.res.Configuration.UI_MODE_NIGHT_YES
    }

    fun setLightSystemBars(light: Boolean) {
        activityRef.get()?.let { activity ->
            activity.runOnUiThread {
                activity.setLightSystemBars(light)
            }
        }
    }

    fun setUiZoom(zoom: Float) {
        val clamped = if (zoom.isFinite() && zoom > 0f) zoom else 1f
        uiZoom = clamped
        activityRef.get()?.setUiZoom(clamped)
    }

    companion object {
        val io = java.util.concurrent.Executors.newSingleThreadExecutor()
        @Volatile private var pendingApk: String? = null
        @Volatile private var uiZoom: Float = 1f

        fun currentUiZoom(): Float = uiZoom

        fun resumeInstaller(activity: RustZoneActivity) {
            val prefs = activity.applicationContext.getSharedPreferences(
                "rustzone_updater",
                Context.MODE_PRIVATE,
            )
            val path = pendingApk ?: prefs.getString("pending_apk", null) ?: return
            pendingApk = null
            prefs.edit().remove("pending_apk").apply()
            if (activity.packageManager.canRequestPackageInstalls()) instance?.openTarget(path)
        }

        fun flushWrites() {
            io.execute { nativeFlushWrites() }
        }

        fun trim(level: Int) {
            io.execute { PdfRendererHelper.close() }
            nativeTrimMemory(level)
        }

        fun notifySystemThemeChanged() {
            nativeSystemThemeChanged()
        }

        @JvmStatic external fun nativeFlushWrites()
        @JvmStatic external fun nativeSync(job: Int)
        @JvmStatic external fun nativeStopSync(job: Int)
        @JvmStatic external fun nativeOpenPage(page: String)
        @JvmStatic external fun nativeTrimMemory(level: Int)
        @JvmStatic external fun nativeSystemThemeChanged()
        private const val NOTIFICATION_CHANNEL_ID = "rustzone_updates"
        private val nextNotificationId = AtomicInteger(1000)

        @Volatile
        private var instance: RustZoneBridge? = null

        @JvmStatic
        external fun nativeInit(
            bridge: RustZoneBridge,
            filesDir: String,
            cacheDir: String,
            downloadsDir: String,
        )

        @JvmStatic
        external fun nativeOnWebLoginResult(cookieHeader: String, errorMessage: String)

        @JvmStatic
        external fun nativeOnSilentLoginResult(status: String, cookieHeader: String)

        @JvmStatic
        external fun nativeOnMfaPrompt(code: String)

        fun attach(activity: RustZoneActivity) {
            attach(activity.applicationContext).updateActivity(activity)
        }

        /**
         * Android describes the network's proxy in Java properties. The native HTTP clients read
         * environment variables, once, when the first request is made.
         */
        private fun useSystemProxy() {
            try {
                val host = System.getProperty("https.proxyHost")
                if (host.isNullOrBlank()) return
                val port = System.getProperty("https.proxyPort")?.toIntOrNull() ?: 443
                android.system.Os.setenv("HTTPS_PROXY", "http://$host:$port", false)
                val direct = System.getProperty("http.nonProxyHosts").orEmpty()
                    .split('|').map { it.trim().removePrefix("*") }.filter { it.isNotEmpty() }
                if (direct.isNotEmpty()) {
                    android.system.Os.setenv("NO_PROXY", direct.joinToString(","), false)
                }
            } catch (_: Throwable) {
                // Connect directly.
            }
        }

        /** Connects the native library without a window, for background checks. */
        fun attach(context: Context): RustZoneBridge {
            val appCtx = context.applicationContext
            val bridge = instance ?: synchronized(this) {
                instance ?: RustZoneBridge(appCtx).also {
                    useSystemProxy()
                    instance = it
                }
            }
            val downloadsDir = appCtx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
                ?: File(appCtx.filesDir, "downloads")
            downloadsDir.mkdirs()
            nativeInit(
                bridge,
                appCtx.filesDir.absolutePath,
                appCtx.cacheDir.absolutePath,
                downloadsDir.absolutePath,
            )
            return bridge
        }

        fun deliverWebLoginResult(cookieHeader: String, errorMessage: String) {
            nativeOnWebLoginResult(cookieHeader, errorMessage)
        }

        fun deliverSilentLoginResult(status: String, cookieHeader: String) {
            nativeOnSilentLoginResult(status, cookieHeader)
        }
    }
}
