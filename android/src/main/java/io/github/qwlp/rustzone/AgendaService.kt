package io.github.qwlp.rustzone

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.drawable.Icon
import android.os.Build
import android.text.format.DateUtils
import android.view.View
import android.widget.RemoteViews
import android.widget.RemoteViewsService
import java.time.LocalDate

/** Gives [DeadlineWidget] its rows, so that they scroll. */
class AgendaService : RemoteViewsService() {
    override fun onGetViewFactory(intent: Intent): RemoteViewsFactory = Agenda(applicationContext)
}

private class Agenda(private val context: Context) : RemoteViewsService.RemoteViewsFactory {
    /** Something on a day, or the day itself. */
    private class Row(val day: LocalDate, val item: WidgetItem?)

    private var rows = emptyList<Row>()
    private var now = 0L
    private var today: LocalDate = LocalDate.now()

    override fun onCreate() = Unit

    override fun onDestroy() = Unit

    override fun onDataSetChanged() {
        now = System.currentTimeMillis()
        today = LocalDate.now()
        rows = WidgetData.read(context, now).items
            .groupBy { it.day(today) }
            .toSortedMap()
            .flatMap { (day, items) ->
                val sorted = items.sortedWith(compareBy({ !it.allDay }, { it.start }))
                listOf(Row(day, null)) + sorted.map { Row(day, it) }
            }
    }

    private fun view(name: String) = WidgetData.res(context, "id", name)

    private fun layout(name: String) =
        RemoteViews(context.packageName, WidgetData.res(context, "layout", name))

    override fun getViewAt(position: Int): RemoteViews? {
        val row = rows.getOrNull(position) ?: return null
        val item = row.item ?: return layout("deadline_widget_day").apply {
            setTextViewText(view("widget_day"), WidgetData.dayLabel(context, row.day, today))
            setOnClickFillInIntent(view("widget_day"), page("calendar"))
        }
        val on = item.on(now) && !item.allDay
        val (label, color) = when {
            on -> "Until ${WidgetData.clock(context, item.end)}" to "widget_now"
            item.allDay -> (if (item.work && !item.happening) "Due" else "") to urgency(item)
            item.work && !item.happening -> "Due ${WidgetData.clock(context, item.start)}" to urgency(item)
            else -> WidgetData.clock(context, item.start) to "widget_text"
        }
        return layout("deadline_widget_row").apply {
            setTile(this, item, row.day)
            setTextViewText(view("widget_title"), item.title)
            setTextViewText(view("widget_course"), item.detail)
            setViewVisibility(view("widget_second"), shown(label.isNotEmpty() || item.detail.isNotEmpty()))
            setTextViewText(view("widget_due"), label)
            setViewVisibility(view("widget_due"), shown(label.isNotEmpty()))
            if (Build.VERSION.SDK_INT >= 31) {
                setColor(view("widget_due"), "setTextColor", WidgetData.res(context, "color", color))
            } else {
                setTextColor(view("widget_due"), WidgetData.color(context, color))
            }
            setOnClickFillInIntent(view("widget_row"), page(if (item.work) "deadlines" else "calendar"))
        }
    }

    /** From Android 12 the home screen picks the shade itself, also when dark mode is switched. */
    private fun setTile(views: RemoteViews, item: WidgetItem, day: LocalDate) {
        if (Build.VERSION.SDK_INT < 31 || item.image != null) {
            views.setImageViewBitmap(view("widget_tile"), WidgetData.tile(context, item, day))
            return
        }
        fun icon(night: Int): Icon {
            val config = Configuration(context.resources.configuration)
            config.uiMode = config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv() or night
            return Icon.createWithBitmap(WidgetData.tile(context.createConfigurationContext(config), item, day))
        }
        views.setIcon(
            view("widget_tile"),
            "setImageIcon",
            icon(Configuration.UI_MODE_NIGHT_NO),
            icon(Configuration.UI_MODE_NIGHT_YES),
        )
    }

    private fun shown(visible: Boolean) = if (visible) View.VISIBLE else View.GONE

    private fun urgency(item: WidgetItem) = when {
        item.start - now < DateUtils.DAY_IN_MILLIS -> "widget_urgent"
        item.start - now < 3 * DateUtils.DAY_IN_MILLIS -> "widget_soon"
        else -> "widget_muted"
    }

    private fun page(name: String) = Intent().putExtra(RustZoneActivity.EXTRA_PAGE, name)

    override fun getCount() = rows.size

    override fun getLoadingView(): RemoteViews = layout("deadline_widget_loading")

    override fun getViewTypeCount() = 3

    override fun getItemId(position: Int) = position.toLong()

    override fun hasStableIds() = false
}
