package io.github.qwlp.rustzone

import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.format.DateUtils
import android.view.View
import android.widget.RemoteViews
import java.time.LocalDate
import java.time.ZoneId

/**
 * Home screen widget with what is coming up, by day: classes, other events and deadlines. It
 * draws what `src/widget.rs` last stored, so it needs neither the network nor the native library.
 * The class keeps its first name because placed widgets refer to it. [AgendaService] has its rows.
 */
class DeadlineWidget : AppWidgetProvider() {

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        SyncJobService.schedule(context)
        redraw(context)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        id: Int,
        options: Bundle,
    ) = draw(context, manager, id)

    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_REFRESH -> {
                WidgetData.setRefreshing(context, true)
                redraw(context)
                SyncJobService.runNow(context)
            }
            ACTION_TICK -> redraw(context)
            else -> super.onReceive(context, intent)
        }
    }

    companion object {
        private const val ACTION_REFRESH = "io.github.qwlp.rustzone.REFRESH_WIDGET"
        private const val ACTION_TICK = "io.github.qwlp.rustzone.TICK_WIDGET"

        fun store(context: Context, payload: String) {
            WidgetData.store(context, payload)
            redraw(context)
        }

        fun finishRefresh(context: Context) {
            WidgetData.setRefreshing(context, false)
            redraw(context)
        }

        /** Draws every widget again, and arranges for the next time one would be out of date. */
        fun redraw(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            val agendas = manager.getAppWidgetIds(ComponentName(context, DeadlineWidget::class.java))
            val classes = manager.getAppWidgetIds(ComponentName(context, NextClassWidget::class.java))
            agendas.forEach { draw(context, manager, it) }
            classes.forEach { NextClassWidget.draw(context, manager, it) }

            val alarms = context.getSystemService(AlarmManager::class.java) ?: return
            val tick = PendingIntent.getBroadcast(
                context,
                3,
                Intent(context, DeadlineWidget::class.java).setAction(ACTION_TICK),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            if (agendas.isEmpty() && classes.isEmpty()) {
                alarms.cancel(tick)
                return
            }
            val now = System.currentTimeMillis()
            val items = WidgetData.read(context, now).items
            val midnight = LocalDate.now().plusDays(1).atStartOfDay(ZoneId.systemDefault()).toInstant().toEpochMilli()
            val times = items.flatMap { listOf(it.start, it.end) }.filter { it > now } + midnight
            // A class that is on also shows how far it has got.
            val moving = classes.isNotEmpty() && items.any { it.on(now) && !it.allDay }
            val next = if (moving) minOf(times.min(), now + 5 * DateUtils.MINUTE_IN_MILLIS) else times.min()
            // Waits for the phone to be awake, as nobody is looking before that.
            alarms.set(AlarmManager.RTC, next + 1000, tick)
        }

        private fun draw(context: Context, manager: AppWidgetManager, id: Int) {
            fun view(name: String) = WidgetData.res(context, "id", name)
            val now = System.currentTimeMillis()
            val data = WidgetData.read(context, now)
            val views = RemoteViews(context.packageName, WidgetData.res(context, "layout", "deadline_widget"))

            val list = view("widget_rows")
            val service = Intent(context, AgendaService::class.java).putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
            // Android tells adapters apart by their data, not their extras.
            service.data = Uri.parse(service.toUri(Intent.URI_INTENT_SCHEME))
            @Suppress("DEPRECATION")
            views.setRemoteAdapter(list, service)
            val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            views.setPendingIntentTemplate(
                list,
                PendingIntent.getActivity(
                    context,
                    4,
                    // Each row adds the page it opens.
                    WidgetData.pageIntent(context, "").apply { removeExtra(RustZoneActivity.EXTRA_PAGE) },
                    PendingIntent.FLAG_UPDATE_CURRENT or mutable,
                ),
            )

            fun show(name: String, visible: Boolean) =
                views.setViewVisibility(view(name), if (visible) View.VISIBLE else View.GONE)
            show("widget_rows", data.items.isNotEmpty())
            show("widget_message", data.items.isEmpty())
            views.setTextViewText(
                view("widget_message"),
                if (data.signedIn) "Nothing coming up" else "Open RustZone to sign in",
            )
            views.setTextViewText(
                view("widget_status"),
                when {
                    data.items.isNotEmpty() && !data.signedIn -> "Sign in to update"
                    // Only worth saying once it may be out of date.
                    data.updated == 0L || now - data.updated < 3 * DateUtils.HOUR_IN_MILLIS -> ""
                    DateUtils.isToday(data.updated) -> "Updated ${WidgetData.clock(context, data.updated)}"
                    else -> "Updated " + DateUtils.formatDateTime(
                        context,
                        data.updated,
                        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH,
                    )
                },
            )
            show("widget_refresh", !data.refreshing)
            show("widget_refreshing", data.refreshing)

            views.setOnClickPendingIntent(android.R.id.background, WidgetData.openPage(context, "calendar"))
            views.setOnClickPendingIntent(
                view("widget_refresh"),
                PendingIntent.getBroadcast(
                    context,
                    2,
                    Intent(context, DeadlineWidget::class.java).setAction(ACTION_REFRESH),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
            manager.updateAppWidget(id, views)
            @Suppress("DEPRECATION")
            manager.notifyAppWidgetViewDataChanged(id, list)
        }
    }
}
