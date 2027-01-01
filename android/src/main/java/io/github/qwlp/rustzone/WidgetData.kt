package io.github.qwlp.rustzone

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Shader
import android.graphics.Typeface
import android.text.format.DateUtils
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.util.Formatter
import java.util.Locale

/** A deadline, class or other event, as `src/widget.rs` stored it. Times are in milliseconds. */
class WidgetItem(json: JSONObject) {
    val work = json.getBoolean("work")
    val title: String = json.getString("title")
    val detail: String = json.getString("detail")
    val start = json.getLong("start") * 1000
    val end = json.getLong("end") * 1000
    val allDay = json.getBoolean("allDay")
    /** Whether it belongs to one of the user's modules. */
    val module = json.getBoolean("module")
    /** An event in LearningZone's own calendar, which nobody has to hand in. */
    val happening = json.optBoolean("event")
    val image: String? = if (json.isNull("image")) null else json.getString("image")
    val color = json.optInt("color") % 5

    // A deadline without a time is stored as the end of its day in UTC.
    private val zone: ZoneId = if (work && allDay) ZoneOffset.UTC else ZoneId.systemDefault()

    fun over(now: Long) = maxOf(start, end) <= now

    fun on(now: Long) = !work && now in start until end

    /** The day it is listed under: one that began earlier is still on today. */
    fun day(today: LocalDate): LocalDate = maxOf(Instant.ofEpochMilli(start).atZone(zone).toLocalDate(), today)
}

/** What all the home screen widgets have in common. */
object WidgetData {
    private const val PREFS = "rustzone_widget"
    private const val KEY_PAYLOAD = "payload"
    private const val KEY_UPDATED = "updated"
    private const val KEY_REFRESHING = "refreshing"

    class Contents(
        val signedIn: Boolean,
        val calendars: Boolean,
        val refreshing: Boolean,
        /** When LearningZone was last checked, or 0. */
        val updated: Long,
        val items: List<WidgetItem>,
    )

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun store(context: Context, payload: String) {
        val edit = prefs(context).edit()
        if (payload.isEmpty()) {
            edit.clear()
        } else {
            edit.putString(KEY_PAYLOAD, payload)
            val updated = JSONObject(payload).optLong("updated")
            if (updated > 0) edit.putLong(KEY_UPDATED, updated)
        }
        edit.commit()
    }

    fun setRefreshing(context: Context, refreshing: Boolean) {
        val edit = prefs(context).edit()
        if (refreshing) edit.putLong(KEY_REFRESHING, System.currentTimeMillis()) else edit.remove(KEY_REFRESHING)
        edit.commit()
    }

    /** Leaves out what ended since it was stored. */
    fun read(context: Context, now: Long): Contents {
        val prefs = prefs(context)
        val data = prefs.getString(KEY_PAYLOAD, null)?.let { runCatching { JSONObject(it) }.getOrNull() }
        val list = data?.optJSONArray("items")
        // An update can find what an older version stored.
        val items = (0 until (list?.length() ?: 0))
            .mapNotNull { runCatching { WidgetItem(list!!.getJSONObject(it)) }.getOrNull() }
            .filterNot { it.over(now) }
        return Contents(
            data?.optBoolean("signedIn") == true,
            data?.optBoolean("calendars") == true,
            now - prefs.getLong(KEY_REFRESHING, 0) < 2 * DateUtils.MINUTE_IN_MILLIS,
            prefs.getLong(KEY_UPDATED, 0) * 1000,
            items,
        )
    }

    // The build has no generated R class, so resources are looked up by name.
    fun res(context: Context, type: String, name: String) =
        context.resources.getIdentifier(name, type, context.packageName)

    fun color(context: Context, name: String) = context.getColor(res(context, "color", name))

    fun px(context: Context, dp: Float) = dp * context.resources.displayMetrics.density

    fun clock(context: Context, at: Long): String =
        DateUtils.formatDateTime(context, at, DateUtils.FORMAT_SHOW_TIME)

    fun dayLabel(context: Context, day: LocalDate, today: LocalDate): String = when (day) {
        today -> "Today"
        today.plusDays(1) -> "Tomorrow"
        else -> {
            val at = day.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
            val flags = DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_SHOW_DATE or
                DateUtils.FORMAT_NO_YEAR or DateUtils.FORMAT_ABBREV_ALL
            DateUtils.formatDateRange(context, Formatter(Locale.getDefault()), at, at, flags, "UTC").toString()
        }
    }

    /** What starts a request to open the app at one of its pages. */
    fun pageIntent(context: Context, page: String): Intent =
        Intent(context, RustZoneActivity::class.java)
            .putExtra(RustZoneActivity.EXTRA_PAGE, page)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)

    fun openPage(context: Context, page: String): PendingIntent = PendingIntent.getActivity(
        context,
        page.hashCode(),
        pageIntent(context, page),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** The module's picture cropped to a rounded rectangle, or null if there is none. */
    private fun picture(item: WidgetItem, width: Int, height: Int): BitmapShader? {
        val path = item.image ?: return null
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, size)
        if (size.outWidth <= 0 || size.outHeight <= 0) return null
        var sample = 1
        while (size.outWidth / (sample * 2) >= width && size.outHeight / (sample * 2) >= height) sample *= 2
        val source = BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample })
            ?: return null
        val scale = maxOf(width / source.width.toFloat(), height / source.height.toFloat())
        return BitmapShader(source, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
            setLocalMatrix(
                Matrix().apply {
                    setScale(scale, scale)
                    postTranslate((width - source.width * scale) / 2, (height - source.height * scale) / 2)
                },
            )
        }
    }

    /** What starts a row: the module's picture, or the day of the month in the calendar's colour. */
    fun tile(context: Context, item: WidgetItem, day: LocalDate): Bitmap {
        val (width, height) = px(context, 48f).toInt() to px(context, 42f).toInt()
        val radius = px(context, 10f)
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        val picture = picture(item, width, height)
        if (picture != null) {
            paint.shader = picture
            canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), radius, radius, paint)
            return bitmap
        }
        val color = color(context, "widget_calendar_${item.color}")
        paint.color = Color.argb(0x30, Color.red(color), Color.green(color), Color.blue(color))
        canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), radius, radius, paint)
        paint.color = color
        paint.textSize = px(context, 17f)
        paint.typeface = Typeface.DEFAULT_BOLD
        paint.textAlign = Paint.Align.CENTER
        canvas.drawText(
            day.dayOfMonth.toString(),
            width / 2f,
            height / 2f - (paint.ascent() + paint.descent()) / 2,
            paint,
        )
        return bitmap
    }

    /** The module's picture, or its calendar's colour, darkened so that white text can go over it. */
    fun cover(context: Context, item: WidgetItem, width: Int, height: Int): Bitmap {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val radius = px(context, 22f)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        fun fill() = canvas.drawRoundRect(0f, 0f, width.toFloat(), height.toFloat(), radius, radius, paint)
        val picture = picture(item, width, height)
        if (picture != null) paint.shader = picture else paint.color = color(context, "widget_cover_${item.color}")
        fill()
        val top = Color.argb(if (picture != null) 0x66 else 0, 0, 0, 0)
        val bottom = Color.argb(if (picture != null) 0xd9 else 0x40, 0, 0, 0)
        paint.shader = LinearGradient(0f, 0f, 0f, height.toFloat(), top, bottom, Shader.TileMode.CLAMP)
        fill()
        return bitmap
    }
}
