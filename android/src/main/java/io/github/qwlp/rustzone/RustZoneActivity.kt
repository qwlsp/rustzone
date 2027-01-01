package io.github.qwlp.rustzone

import android.content.Intent
import android.graphics.Color
import android.graphics.Matrix
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.WindowInsetsController
import android.view.WindowManager
import dev.rune.RuneActivity

/**
 * Main Android launcher Activity for RustZone.
 *
 * Subclasses [dev.rune.RuneActivity] to host the native Rune surface while attaching
 * [RustZoneBridge] for DMU LearningZone WebView SSO, native Android [android.graphics.pdf.PdfRenderer]
 * previews, local file intents, and app storage directories.
 */
class RustZoneActivity : RuneActivity() {

    private var preferredRefreshHz: Float = 0f
    private var lightSystemBarsOverride: Boolean? = null
    @Volatile private var uiZoom: Float = 1f
    private val touchZoomMatrix = Matrix()

    private val frameRateSurfaceCallback = object : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {
            applySurfaceFrameRate(holder.surface)
        }

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
            applySurfaceFrameRate(holder.surface)
        }

        override fun surfaceDestroyed(holder: SurfaceHolder) {}
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // Load the native library and attach RustZoneBridge BEFORE super.onCreate(),
        // because RuneActivity.onCreate() creates RuneView and starts RustZone's init_state()
        // which immediately resolves filesDir / cacheDir / cookie path.
        System.loadLibrary(nativeLibraryName())
        RustZoneBridge.attach(this)
        // A recreated activity still has the intent it was first opened with.
        if (savedInstanceState == null) openPage(intent)
        super.onCreate(savedInstanceState)
        SyncJobService.schedule(this)
        configureCutoutAndSystemBars()
        configureHighRefreshRate()
        uiZoom = RustZoneBridge.currentUiZoom()
        runeView.setOnTouchListener { _, event ->
            val z = uiZoom
            if (z == 1f || !z.isFinite() || z <= 0f) {
                false
            } else {
                val scaled = MotionEvent.obtain(event)
                try {
                    touchZoomMatrix.setScale(1f / z, 1f / z)
                    scaled.transform(touchZoomMatrix)
                    runeView.onTouchEvent(scaled)
                } finally {
                    scaled.recycle()
                }
            }
        }
        runeView.holder.addCallback(frameRateSurfaceCallback)
        if (Build.VERSION.SDK_INT >= 33 && savedInstanceState == null &&
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED &&
            !getPreferences(MODE_PRIVATE).getBoolean("notificationAsked", false)) {
            getPreferences(MODE_PRIVATE).edit().putBoolean("notificationAsked", true).apply()
            requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 701)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openPage(intent)
    }

    /** Goes to the page a widget was pressed for. */
    private fun openPage(intent: Intent?) {
        // Opening the app again from the list of recent ones repeats its last intent.
        if (intent == null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        intent.getStringExtra(EXTRA_PAGE)?.let { RustZoneBridge.nativeOpenPage(it) }
    }

    override fun onResume() {
        super.onResume()
        RustZoneBridge.resumeInstaller(this)
        configureCutoutAndSystemBars()
        configureHighRefreshRate()
    }

    override fun onStop() {
        super.onStop()
        RustZoneBridge.flushWrites()
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        configureCutoutAndSystemBars()
        RustZoneBridge.notifySystemThemeChanged()
    }

    fun setLightSystemBars(light: Boolean) {
        lightSystemBarsOverride = light
        applySystemBarAppearance()
    }

    fun setUiZoom(zoom: Float) {
        uiZoom = if (zoom.isFinite() && zoom > 0f) zoom else 1f
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= 10) RustZoneBridge.trim(level)
    }

    @Suppress("DEPRECATION")
    override fun onLowMemory() {
        super.onLowMemory()
        RustZoneBridge.trim(80)
    }

    override fun onDestroy() {
        runeView.holder.removeCallback(frameRateSurfaceCallback)
        super.onDestroy()
    }

    @Suppress("DEPRECATION")
    private fun configureHighRefreshRate() {
        try {
            val activeDisplay = if (Build.VERSION.SDK_INT >= 30) {
                display
            } else {
                windowManager.defaultDisplay
            } ?: return

            val currentMode = activeDisplay.mode
            val bestMode = activeDisplay.supportedModes
                .filter {
                    it.physicalWidth == currentMode.physicalWidth &&
                        it.physicalHeight == currentMode.physicalHeight
                }
                .maxByOrNull { it.refreshRate }
                ?: currentMode

            preferredRefreshHz = bestMode.refreshRate
            val attrs = window.attributes
            if (attrs.preferredDisplayModeId != bestMode.modeId ||
                attrs.preferredRefreshRate != bestMode.refreshRate
            ) {
                attrs.preferredDisplayModeId = bestMode.modeId
                attrs.preferredRefreshRate = bestMode.refreshRate
                window.attributes = attrs
            }
            val surface = runeView.holder.surface
            if (surface != null && surface.isValid) {
                applySurfaceFrameRate(surface)
            }
        } catch (_: Throwable) {
            // Best-effort high refresh rate hint.
        }
    }

    private fun applySurfaceFrameRate(surface: Surface) {
        val hz = preferredRefreshHz
        if (hz <= 0f || !surface.isValid) return
        try {
            if (Build.VERSION.SDK_INT >= 31) {
                surface.setFrameRate(
                    hz,
                    Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                    Surface.CHANGE_FRAME_RATE_ALWAYS,
                )
            } else if (Build.VERSION.SDK_INT >= 30) {
                surface.setFrameRate(hz, Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
            }
        } catch (_: Throwable) {
            // Ignore if vendor SurfaceFlinger rejects frame-rate hint.
        }
    }

    @Suppress("DEPRECATION")
    private fun configureCutoutAndSystemBars() {
        val attrs = window.attributes
        if (Build.VERSION.SDK_INT >= 30) {
            attrs.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        } else if (Build.VERSION.SDK_INT >= 28) {
            attrs.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        window.attributes = attrs

        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= 29) {
            window.isStatusBarContrastEnforced = false
            window.isNavigationBarContrastEnforced = false
        }
        applySystemBarAppearance()
    }

    @Suppress("DEPRECATION")
    private fun applySystemBarAppearance() {
        val light = lightSystemBarsOverride
            ?: (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK != android.content.res.Configuration.UI_MODE_NIGHT_YES)
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.setSystemBarsAppearance(
                if (light) WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS else 0,
                WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS,
            )
        } else {
            var flags = window.decorView.systemUiVisibility
            flags = if (light) {
                flags or android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
            } else {
                flags and (android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR).inv()
            }
            window.decorView.systemUiVisibility = flags
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == REQUEST_CODE_WEB_LOGIN) {
            WebLoginActivity.supplied = null
            val cookie = if (resultCode == RESULT_OK) {
                data?.getStringExtra(WebLoginActivity.EXTRA_COOKIE).orEmpty()
            } else {
                ""
            }
            val error = if (resultCode == RESULT_OK) {
                ""
            } else {
                data?.getStringExtra(WebLoginActivity.EXTRA_ERROR) ?: "Sign-in was cancelled."
            }
            RustZoneBridge.deliverWebLoginResult(cookie, error)
            return
        }
        super.onActivityResult(requestCode, resultCode, data)
    }

    @Suppress("DEPRECATION")
    fun cancelWebLogin() { finishActivity(REQUEST_CODE_WEB_LOGIN) }

    fun startWebLogin(startUrl: String, useSaved: Boolean, supplied: String) {
        // Kept in memory: Intent extras pass through the system and can be saved with the task.
        WebLoginActivity.supplied = CredentialStore.parse(supplied)
        val intent = Intent(this, WebLoginActivity::class.java).apply {
            putExtra(WebLoginActivity.EXTRA_URL, startUrl)
            putExtra("useSaved", useSaved)
        }
        startActivityForResult(intent, REQUEST_CODE_WEB_LOGIN)
    }

    companion object {
        /** The page to open the app at, from a widget. */
        const val EXTRA_PAGE = "page"
        private const val REQUEST_CODE_WEB_LOGIN: Int = 0x525A
    }
}
