package no.mobilkamera

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * Auto-oppdatering uten Play Store.
 *
 * 1. Henter latest.json fra [BuildConfig.UPDATE_URL].
 * 2. Er versionCode nyere, lastes APK-en ned i bakgrunnen og SHA-256 sjekkes.
 * 3. Installeres med PackageInstaller. Android sjekker selv at APK-en er signert
 *    med samme nøkkel som appen du har, så en falsk APK blir avvist.
 *
 * Første oppdatering må du bekrefte én gang. Fra Android 12 er appen da selv
 * «installatør», og senere oppdateringer går uten spørsmål.
 * Oppdateringen kjøres aldri mens kameraet er i bruk.
 */
class Updater(private val context: Context, private val log: (String) -> Unit) {

    data class Update(val versionCode: Long, val versionName: String, val url: String, val sha256: String)

    val enabled: Boolean get() = BuildConfig.UPDATE_URL.startsWith("https://")

    /** Kjøres på en bakgrunnstråd. Returnerer en oppdatering hvis det finnes en nyere versjon. */
    fun check(): Update? {
        if (!enabled) return null
        return try {
            val json = JSONObject(httpGet(BuildConfig.UPDATE_URL).toString(Charsets.UTF_8)).getJSONObject("android")
            val update = Update(
                versionCode = json.getLong("versionCode"),
                versionName = json.getString("versionName"),
                url = json.getString("url"),
                sha256 = json.getString("sha256").lowercase(),
            )
            if (update.versionCode > BuildConfig.VERSION_CODE && update.url.startsWith("https://")) update else null
        } catch (e: Exception) {
            null // ingen nett eller ingen utgivelse ennå: prøv igjen senere
        }
    }

    /** Laster ned, sjekker og installerer. Kjøres på en bakgrunnstråd. */
    fun install(update: Update): Boolean {
        if (!context.packageManager.canRequestPackageInstalls()) {
            log("Ny versjon ${update.versionName} er klar. Tillat «Installer ukjente apper» for Mobilkamera for å oppdatere automatisk.")
            context.startActivity(
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            return false
        }
        val apk = File(context.cacheDir, "update.apk")
        try {
            log("Laster ned versjon ${update.versionName} …")
            apk.writeBytes(httpGet(update.url))
            val hash = MessageDigest.getInstance("SHA-256").digest(apk.readBytes())
                .joinToString("") { "%02x".format(it) }
            if (hash != update.sha256) {
                log("Oppdateringen var skadet (feil sjekksum). Prøver igjen senere.")
                apk.delete()
                return false
            }

            val installer = context.packageManager.packageInstaller
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                setAppPackageName(context.packageName)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                }
            }
            val sessionId = installer.createSession(params)
            installer.openSession(sessionId).use { session ->
                session.openWrite("mobilkamera.apk", 0, apk.length()).use { out ->
                    apk.inputStream().use { it.copyTo(out) }
                    session.fsync(out)
                }
                val intent = Intent(context, UpdateReceiver::class.java)
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                    (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0)
                val pending = PendingIntent.getBroadcast(context, sessionId, intent, flags)
                session.commit(pending.intentSender)
            }
            log("Installerer versjon ${update.versionName} …")
            return true
        } catch (e: Exception) {
            log("Oppdatering feilet: ${e.message}")
            return false
        } finally {
            // APK-en er kopiert inn i installasjonen, så filen kan slettes.
            apk.delete()
        }
    }

    private fun httpGet(url: String): ByteArray {
        var current = URL(url)
        repeat(5) { // følg omdirigeringer (GitHub Releases sender videre til en CDN)
            val conn = current.openConnection() as HttpURLConnection
            conn.connectTimeout = 10_000
            conn.readTimeout = 60_000
            conn.instanceFollowRedirects = false
            conn.setRequestProperty("User-Agent", "Mobilkamera/${BuildConfig.VERSION_NAME}")
            val code = conn.responseCode
            if (code in 300..399) {
                val next = URL(current, conn.getHeaderField("Location"))
                conn.disconnect()
                if (next.protocol != "https") throw IllegalStateException("bare https er lov")
                current = next
                return@repeat
            }
            if (code != 200) throw IllegalStateException("HTTP $code")
            return conn.inputStream.use { it.readBytes() }
        }
        throw IllegalStateException("for mange omdirigeringer")
    }
}

/** Tar imot svar fra PackageInstaller. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                // Første gang: Android ber deg bekrefte oppdateringen.
                @Suppress("DEPRECATION")
                val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            else -> Unit // STATUS_SUCCESS: ny versjon er installert, og den brukes neste gang appen åpnes
        }
    }
}
