package io.github.qwlp.rustzone

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.format.DateUtils
import android.view.View
import android.widget.RemoteViews
import org.json.JSONObject
import java.util.Formatter
import java.util.Locale

/**
 * Home screen widget with the next deadlines. It draws what `src/widget.rs` last stored, so it
 * needs neither the network nor the native library.
 */
class DeadlineWidget : AppWidgetProvider() {

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        SyncJobService.schedule(context)
        ids.forEach { draw(context, manager, it) }
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        id: Int,
        options: Bundle,
    ) = draw(context, manager, id)

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == ACTION_REFRESH) {
            prefs(context).edit().putLong(KEY_REFRESHING, System.currentTimeMillis()).apply()
            redraw(context)
            SyncJobService.runNow(context)
        } else {
            super.onReceive(context, intent)
        }
    }

    companion object {
        private const val ACTION_REFRESH = "io.github.qwlp.rustzone.REFRESH_WIDGET"
        private const val PREFS = "rustzone_widget"
        private const val KEY_PAYLOAD = "payload"
        private const val KEY_UPDATED = "updated"
        private const val KEY_REFRESHING = "refreshing"
        private const val HEADER_DP = 58
        private const val ROW_DP = 44

        private fun prefs(context: Context) =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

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
            redraw(context)
        }

        fun finishRefresh(context: Context) {
            prefs(context).edit().remove(KEY_REFRESHING).commit()
            redraw(context)
        }

        private fun redraw(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            manager.getAppWidgetIds(ComponentName(context, DeadlineWidget::class.java))
                .forEach { draw(context, manager, it) }
        }

        // The build has no generated R class, so resources are looked up by name.
        private fun res(context: Context, type: String, name: String) =
            context.resources.getIdentifier(name, type, context.packageName)

        private fun draw(context: Context, manager: AppWidgetManager, id: Int) {
            fun view(name: String) = res(context, "id", name)
            val prefs = prefs(context)
            val now = System.currentTimeMillis()
            val data = prefs.getString(KEY_PAYLOAD, null)
                ?.let { runCatching { JSONObject(it) }.getOrNull() }
            val views = RemoteViews(context.packageName, res(context, "layout", "deadline_widget"))

            val height = manager.getAppWidgetOptions(id)
                .getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 0)
            val room = ((height - HEADER_DP) / ROW_DP).coerceAtLeast(1)
            val rows = view("widget_rows")
            views.removeAllViews(rows)
            var shown = 0
            val items = data?.optJSONArray("items")
            for (i in 0 until (items?.length() ?: 0)) {
                val item = items!!.getJSONObject(i)
                val due = item.getLong("due") * 1000
                // Deadlines pass between checks.
                if (due <= now) continue
                if (shown == room) break
                val row = RemoteViews(context.packageName, res(context, "layout", "deadline_widget_row"))
                row.setTextViewText(view("widget_title"), item.getString("title"))
                row.setTextViewText(view("widget_course"), item.getString("course"))
                row.setTextViewText(view("widget_due"), label(context, due, now, item.getBoolean("allDay")))
                val color = when {
                    item.getBoolean("event") -> "widget_accent"
                    due - now < DateUtils.DAY_IN_MILLIS -> "widget_urgent"
                    due - now < 3 * DateUtils.DAY_IN_MILLIS -> "widget_soon"
                    else -> "widget_muted"
                }
                row.setTextColor(view("widget_due"), context.getColor(res(context, "color", color)))
                views.addView(rows, row)
                shown++
            }

            val signedIn = data?.optBoolean("signedIn") == true
            val refreshing = now - prefs.getLong(KEY_REFRESHING, 0) < 2 * DateUtils.MINUTE_IN_MILLIS
            views.setViewVisibility(rows, if (shown > 0) View.VISIBLE else View.GONE)
            views.setViewVisibility(view("widget_message"), if (shown > 0) View.GONE else View.VISIBLE)
            views.setTextViewText(
                view("widget_message"),
                if (signedIn) "No upcoming deadlines" else "Open RustZone to sign in",
            )
            views.setTextViewText(
                view("widget_status"),
                when {
                    refreshing -> "Updating…"
                    data == null -> ""
                    !signedIn -> "Sign in to update"
                    !prefs.contains(KEY_UPDATED) -> "Not updated yet"
                    else -> {
                        val at = prefs.getLong(KEY_UPDATED, 0) * 1000
                        val flags = if (DateUtils.isToday(at)) {
                            DateUtils.FORMAT_SHOW_TIME
                        } else {
                            DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH
                        }
                        "Updated ${DateUtils.formatDateTime(context, at, flags)}"
                    }
                },
            )

            val immutable = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            views.setOnClickPendingIntent(
                android.R.id.background,
                PendingIntent.getActivity(
                    context,
                    1,
                    Intent(context, RustZoneActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    immutable,
                ),
            )
            views.setOnClickPendingIntent(
                view("widget_refresh"),
                PendingIntent.getBroadcast(
                    context,
                    2,
                    Intent(context, DeadlineWidget::class.java).setAction(ACTION_REFRESH),
                    immutable,
                ),
            )
            manager.updateAppWidget(id, views)
        }

        private fun label(context: Context, due: Long, now: Long, allDay: Boolean): String {
            // A date without a time is stored as the end of that day in UTC.
            val zone = if (allDay) "UTC" else null
            fun format(flags: Int) =
                DateUtils.formatDateRange(context, Formatter(Locale.getDefault()), due, due, flags, zone)
                    .toString()
            val time = if (allDay) "" else " " + format(DateUtils.FORMAT_SHOW_TIME)
            return when {
                allDay -> format(DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL)
                DateUtils.isToday(due) -> "Today$time"
                DateUtils.isToday(due - DateUtils.DAY_IN_MILLIS) -> "Tomorrow$time"
                due - now < 6 * DateUtils.DAY_IN_MILLIS ->
                    format(DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_ABBREV_WEEKDAY) + time
                else -> format(DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL)
            }
        }
    }
}
