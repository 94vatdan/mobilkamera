package no.mobilkamera

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.Size
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.SeekBar
import android.widget.Spinner
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast

/**
 * Innstillinger: profil, kamera, oppløsning, bildefrekvens, bitrate, skjerm og oppdatering.
 * Lagres med en gang. Bitrate endres uten avbrudd; resten gir et kort hakk hvis kameraet er i bruk.
 * Bygd uten AndroidX, så appen holder seg liten.
 */
@Suppress("DEPRECATION") // Switch er enkel og finnes uten AndroidX
class SettingsActivity : Activity() {

    private lateinit var store: SettingsStore
    private lateinit var settings: StreamSettings
    private lateinit var content: LinearLayout
    private var ready = false

    private val accent = Color.parseColor("#6D3BFF")
    private val card = Color.parseColor("#1B1340")

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        store = SettingsStore(this)
        settings = store.load()
        build()
    }

    private fun dp(v: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()

    private fun build() {
        ready = false
        content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(16), dp(20), dp(32))
        }
        setContentView(ScrollView(this).apply {
            setBackgroundColor(Color.parseColor("#0E0A24"))
            addView(content)
        })

        // Topp: logo + tittel
        content.addView(LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(ImageView(this@SettingsActivity).apply {
                setImageResource(R.mipmap.ic_launcher)
                layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
            })
            addView(TextView(this@SettingsActivity).apply {
                text = "Innstillinger"
                textSize = 24f
                setTypeface(typeface, Typeface.BOLD)
                setTextColor(Color.WHITE)
                setPadding(dp(12), 0, 0, 0)
            })
        })

        val caps = store.capabilities
        val profiles = Profile.entries

        section("Profil")
        content.addView(spinner(profiles.map { it.label }, profiles.indexOf(store.profile)) { i ->
            settings = store.applyProfile(profiles[i], settings)
            rebuild()
        }, lp(top = 8))

        section("Video")
        val cameras = caps.cameras()
        row("Kamera") {
            spinner(cameras.map { it.label }, cameras.indexOfFirst { it.id == settings.cameraId }.coerceAtLeast(0)) { i ->
                val id = cameras[i].id
                val sizes = caps.sizes(id)
                val size = sizes.firstOrNull { it == settings.size } ?: sizes.lastOrNull { it.height <= 1080 } ?: sizes.first()
                val fps = caps.fps(id, size).let { f -> if (settings.fps in f) settings.fps else f.last { it <= 30 } }
                update(settings.copy(cameraId = id, width = size.width, height = size.height, fps = fps), rebuild = true)
            }
        }

        val sizes = caps.sizes(settings.cameraId)
        row("Oppløsning") {
            spinner(sizes.map { sizeLabel(it) }, sizes.indexOf(settings.size).coerceAtLeast(0)) { i ->
                val s = sizes[i]
                val fpsList = caps.fps(settings.cameraId, s)
                val fps = if (settings.fps in fpsList) settings.fps else fpsList.last { it <= 30 }
                update(settings.copy(width = s.width, height = s.height, fps = fps), rebuild = true)
            }
        }

        val fpsList = caps.fps(settings.cameraId, settings.size)
        row("Bildefrekvens") {
            spinner(fpsList.map { "$it fps" }, fpsList.indexOf(settings.fps).coerceAtLeast(0)) { i ->
                update(settings.copy(fps = fpsList[i]))
            }
        }

        val bitrateLabel = TextView(this).apply { setTextColor(Color.WHITE); textSize = 16f }
        fun showBitrate(v: Int) {
            bitrateLabel.text = "Bitrate: $v Mbit/s" + when {
                v < 4 -> "  (sparer nett, mykere bilde)"
                v > 20 -> "  (krever sterkt Wi-Fi)"
                else -> ""
            }
        }
        showBitrate(settings.bitrateMbps)
        content.addView(bitrateLabel, lp(top = 16))
        content.addView(SeekBar(this).apply {
            max = 39 // 1–40 Mbit/s
            progress = settings.bitrateMbps - 1
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(sb: SeekBar, p: Int, fromUser: Boolean) = showBitrate(p + 1)
                override fun onStartTrackingTouch(sb: SeekBar) = Unit
                override fun onStopTrackingTouch(sb: SeekBar) = update(settings.copy(bitrateMbps = sb.progress + 1))
            })
        }, lp(top = 4))

        hint(
            "Discord, Teams og Zoom sender sjelden mer enn 1080p videre, så høyere oppløsning hjelper mest i OBS. " +
                "Windows-kameraet leverer 1080p i fase 1, og annen oppløsning skaleres dit."
        )

        section("Mobilen")
        switch("Demp skjermen mens den sender", settings.dimScreen) { update(settings.copy(dimScreen = it)) }
        hint("Sparer batteri og varme. Strømmen går som før.")

        section("Oppdateringer")
        switch("Oppdater automatisk", settings.autoUpdate) { update(settings.copy(autoUpdate = it)) }
        content.addView(Button(this).apply {
            text = "Se etter oppdatering nå"
            background = GradientDrawable().apply { setColor(accent); cornerRadius = dp(10).toFloat() }
            setTextColor(Color.WHITE)
            setOnClickListener { checkForUpdate() }
        }, lp(top = 12))
        hint("Versjon ${BuildConfig.VERSION_NAME}. Oppdateringer installeres aldri mens kameraet er i bruk.")

        content.post { ready = true }
    }

    // ---- Byggeklosser ----

    private fun lp(top: Int = 0) = LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
    ).apply { topMargin = dp(top) }

    private fun section(title: String) {
        content.addView(TextView(this).apply {
            text = title.uppercase()
            textSize = 13f
            letterSpacing = 0.08f
            setTextColor(Color.parseColor("#9F8CFF"))
            setTypeface(typeface, Typeface.BOLD)
        }, lp(top = 28))
    }

    private fun hint(text: String) {
        content.addView(TextView(this).apply {
            this.text = text
            textSize = 13f
            setTextColor(Color.parseColor("#A9A3C9"))
        }, lp(top = 6))
    }

    private fun row(label: String, control: () -> View) {
        content.addView(TextView(this).apply {
            text = label
            textSize = 16f
            setTextColor(Color.WHITE)
        }, lp(top = 14))
        content.addView(control(), lp(top = 4))
    }

    private fun spinner(items: List<String>, selected: Int, onSelect: (Int) -> Unit): Spinner {
        val sp = Spinner(this).apply {
            adapter = ArrayAdapter(this@SettingsActivity, android.R.layout.simple_spinner_dropdown_item, items)
            setSelection(selected.coerceIn(0, (items.size - 1).coerceAtLeast(0)))
            background = GradientDrawable().apply { setColor(card); cornerRadius = dp(10).toFloat() }
            setPadding(dp(8), dp(8), dp(8), dp(8))
            onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
                override fun onItemSelected(p: AdapterView<*>?, v: View?, pos: Int, id: Long) {
                    if (ready && pos != selected) onSelect(pos)
                }
                override fun onNothingSelected(p: AdapterView<*>?) = Unit
            }
        }
        return sp
    }

    private fun switch(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
        content.addView(Switch(this).apply {
            text = label
            textSize = 16f
            setTextColor(Color.WHITE)
            isChecked = checked
            setOnCheckedChangeListener { _, v -> if (ready) onChange(v) }
        }, lp(top = 12))
    }

    private fun sizeLabel(s: Size) = when (s.height) {
        720 -> "720p (1280×720)"
        1080 -> "1080p (1920×1080)"
        1440 -> "1440p (2560×1440)"
        2160 -> "4K (3840×2160)"
        else -> "${s.width}×${s.height}"
    }

    // ---- Lagring ----

    /** En manuell endring gjør profilen til «Egendefinert». */
    private fun update(new: StreamSettings, rebuild: Boolean = false) {
        settings = new
        store.save(new)
        val wasProfile = store.profile != Profile.CUSTOM
        if (wasProfile) store.profile = Profile.CUSTOM
        // Bygg siden på nytt når valgene avhenger av hverandre (kamera → oppløsninger → fps),
        // eller når profilvelgeren må vise «Egendefinert».
        if (rebuild || wasProfile) rebuild()
    }

    private fun rebuild() {
        val y = (content.parent as? ScrollView)?.scrollY ?: 0
        build()
        content.post { (content.parent as? ScrollView)?.scrollTo(0, y) }
    }

    private fun checkForUpdate() {
        val updater = Updater(applicationContext) { msg -> runOnUiThread { Toast.makeText(this, msg, Toast.LENGTH_LONG).show() } }
        if (!updater.enabled) {
            Toast.makeText(this, "Denne versjonen er bygget uten oppdaterings-adresse.", Toast.LENGTH_LONG).show()
            return
        }
        Toast.makeText(this, "Ser etter oppdatering …", Toast.LENGTH_SHORT).show()
        Thread {
            val u = updater.check()
            if (u == null) {
                runOnUiThread { Toast.makeText(this, "Du har nyeste versjon.", Toast.LENGTH_SHORT).show() }
            } else {
                updater.install(u)
            }
        }.start()
    }
}
