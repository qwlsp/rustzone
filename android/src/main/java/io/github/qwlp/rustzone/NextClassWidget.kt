package io.github.qwlp.rustzone

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.content.res.Configuration
import android.os.Bundle
import android.view.View
import android.widget.RemoteViews
import java.time.LocalDate

/**
 * Home screen widget with the class that is on or comes next, over its module's picture. It reads
 * the same [WidgetData] as [DeadlineWidget], which also redraws it.
 */
class NextClassWidget : AppWidgetProvider() {

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        SyncJobService.schedule(context)
        DeadlineWidget.redraw(context)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        id: Int,
        options: Bundle,
    ) = draw(context, manager, id)

    companion object {
        fun draw(context: Context, manager: AppWidgetManager, id: Int) {
            fun view(name: String) = WidgetData.res(context, "id", name)
            val now = System.currentTimeMillis()
            val today = LocalDate.now()
            val data = WidgetData.read(context, now)
            val events = data.items.filter { !it.work && !it.allDay }
            // Another event stands in where no class is named after a module.
            val item = events.firstOrNull { it.module } ?: events.firstOrNull()

            val views = RemoteViews(context.packageName, WidgetData.res(context, "layout", "class_widget"))
            views.setOnClickPendingIntent(android.R.id.background, WidgetData.openPage(context, "calendar"))
            // The cover has its own rounded corners. A card behind it would show around them.
            views.setInt(
                android.R.id.background,
                "setBackgroundResource",
                if (item == null) WidgetData.res(context, "drawable", "widget_background") else 0,
            )
            views.setViewVisibility(view("class_body"), if (item == null) View.GONE else View.VISIBLE)
            views.setViewVisibility(view("class_cover"), if (item == null) View.GONE else View.VISIBLE)
            views.setViewVisibility(view("class_message"), if (item == null) View.VISIBLE else View.GONE)
            if (item == null) {
                views.setTextViewText(
                    view("class_message"),
                    when {
                        !data.signedIn -> "Open RustZone to sign in"
                        !data.calendars -> "Import your timetable in RustZone"
                        else -> "No classes coming up"
                    },
                )
                manager.updateAppWidget(id, views)
                return
            }

            val options = manager.getAppWidgetOptions(id)
            val upright = context.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
            fun size(up: String, across: String, otherwise: Int) =
                options.getInt(if (upright) up else across).takeIf { it > 0 } ?: otherwise
            val width = size(
                AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH, 180,
            )
            val height = size(
                AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 110,
            )
            views.setImageViewBitmap(
                view("class_cover"),
                WidgetData.cover(
                    context,
                    item,
                    WidgetData.px(context, width.toFloat()).toInt(),
                    WidgetData.px(context, height.toFloat()).toInt(),
                ),
            )

            val on = item.on(now)
            val end = WidgetData.clock(context, item.end)
            views.setTextViewText(
                view("class_day"),
                if (on) "Now" else WidgetData.dayLabel(context, item.day(today), today),
            )
            views.setTextViewText(view("class_title"), item.title)
            views.setTextViewText(
                view("class_time"),
                when {
                    on -> "Until $end"
                    item.end <= item.start -> end
                    else -> "${WidgetData.clock(context, item.start)} to $end"
                },
            )
            views.setTextViewText(view("class_place"), item.detail)
            views.setViewVisibility(
                view("class_place"),
                if (item.detail.isEmpty()) View.GONE else View.VISIBLE,
            )
            views.setViewVisibility(view("class_progress"), if (on) View.VISIBLE else View.GONE)
            if (on) {
                val done = (now - item.start) * 100 / (item.end - item.start)
                views.setProgressBar(view("class_progress"), 100, done.toInt(), false)
            }
            manager.updateAppWidget(id, views)
        }
    }
}
