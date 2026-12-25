package io.github.qwlp.rustzone

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build

/**
 * Checks LearningZone about once an hour, also while RustZone is closed. The check itself is
 * `src/sync.rs`; it sends the notifications and updates [DeadlineWidget].
 */
class SyncJobService : JobService() {

    override fun onStartJob(params: JobParameters): Boolean {
        Thread({
            try {
                System.loadLibrary("rustzone")
                RustZoneBridge.attach(this)
                RustZoneBridge.nativeSync(params.jobId)
            } catch (_: Throwable) {
                // The next scheduled check tries again.
            } finally {
                DeadlineWidget.finishRefresh(this)
                jobFinished(params, false)
            }
        }, "rz-sync").start()
        return true
    }

    // Android wants the time back, or the network went away. A check that was cut short
    // announces nothing, so ask for another go.
    override fun onStopJob(params: JobParameters): Boolean {
        try {
            RustZoneBridge.nativeStopSync(params.jobId)
        } catch (_: Throwable) {
            // The library had not loaded yet.
        }
        return true
    }

    companion object {
        private const val HOURLY = 1
        private const val NOW = 2

        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
            // Scheduling again would restart the hour each time the app opens.
            if (scheduler.getPendingJob(HOURLY) != null) return
            scheduler.schedule(
                job(context, HOURLY)
                    .setPeriodic(60 * 60 * 1000L)
                    .setPersisted(true)
                    .build(),
            )
        }

        fun runNow(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
            val job = job(context, NOW)
            if (Build.VERSION.SDK_INT >= 31) job.setExpedited(true)
            if (scheduler.schedule(job.build()) != JobScheduler.RESULT_SUCCESS &&
                Build.VERSION.SDK_INT >= 31
            ) {
                // Out of expedited time for today.
                scheduler.schedule(job.setExpedited(false).build())
            }
        }

        private fun job(context: Context, id: Int) =
            JobInfo.Builder(id, ComponentName(context, SyncJobService::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
    }
}
