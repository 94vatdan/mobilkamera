package no.mobilkamera

import java.io.BufferedOutputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.OutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import android.os.SystemClock

/**
 * Protokollserver (port 27183) for PC-/Mac-appen. Se docs/protokoll.md.
 *
 * PC-en holder forbindelsen åpen hele tiden, men kameraet går bare
 * mellom START og STOP. En ny tilkobling erstatter en gammel.
 */
class ControlServer(
    private val port: Int,
    private val helloJson: () -> String,
    private val onStart: (address: String) -> Unit,
    private val onStop: () -> Unit,
    private val onKeyFrameRequest: () -> Unit,
) {
    companion object {
        const val HELLO: Byte = 0x01
        const val START: Byte = 0x02
        const val STOP: Byte = 0x03
        const val VIDEO: Byte = 0x04
        const val KEYFRAME: Byte = 0x06
        const val PING: Byte = 0x07

        const val FLAG_KEY = 0x01
        const val FLAG_CONFIG = 0x02

        const val HEADER_SIZE = 16
        const val MAX_PAYLOAD = 64 * 1024

        /** Liten sendebuffer: video skal heller kastes enn bli liggende i kø. */
        const val SEND_BUFFER = 64 * 1024
        /** Ligger et bilde i kø lenger enn dette, kastes køen og vi hopper til neste nøkkelbilde. */
        const val MAX_QUEUE_AGE_NS = 100_000_000L
        /** I header-feltet «reservert»: bildets alder i ms da det ble sendt. Ukjent = 0xFFFF. */
        const val AGE_UNKNOWN = 0xFFFF
    }

    private class Frame(val flags: Int, val ptsUs: Long, val data: ByteArray, val queuedNs: Long)

    private val lock = Object()
    private val queue = ArrayDeque<Frame>()
    private var waitingForKey = false
    @Volatile var droppedFrames = 0L
        private set

    private var serverSocket: ServerSocket? = null
    @Volatile private var client: Socket? = null
    @Volatile private var out: OutputStream? = null
    @Volatile private var streaming = false
    @Volatile private var running = false
    private val writeLock = Any()

    fun start() {
        running = true
        Thread({ acceptLoop() }, "mobilkamera-control").apply { isDaemon = true }.start()
        Thread({ senderLoop() }, "mobilkamera-sender").apply {
            isDaemon = true
            priority = Thread.MAX_PRIORITY
        }.start()
    }

    /** Sender videobilder fra køen, så koderen aldri venter på nettverket. */
    private fun senderLoop() {
        while (running) {
            val f = synchronized(lock) {
                if (queue.isEmpty()) lock.wait(500)
                queue.removeFirstOrNull()
            } ?: continue
            val age = if (f.flags and FLAG_CONFIG != 0) AGE_UNKNOWN else captureAgeMs(f.ptsUs)
            send(VIDEO, f.flags, f.ptsUs, f.data, age)
        }
    }

    /**
     * Hvor mange ms siden kameraet tok bildet. Kameraets tidsstempel er enten
     * elapsedRealtime- eller nanoTime-klokka, avhengig av mobilen; vi bruker den som gir et rimelig svar.
     */
    private fun captureAgeMs(ptsUs: Long): Int {
        if (ptsUs <= 0) return AGE_UNKNOWN
        val a = SystemClock.elapsedRealtimeNanos() / 1000 - ptsUs
        val b = System.nanoTime() / 1000 - ptsUs
        val best = listOf(a, b).filter { it in 0..2_000_000 }.minOrNull() ?: return AGE_UNKNOWN
        return (best / 1000).toInt().coerceAtMost(AGE_UNKNOWN - 1)
    }

    private fun acceptLoop() {
        try {
            val server = ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(port))
            }
            serverSocket = server
            while (running) {
                val socket = server.accept()
                client?.let { dropClient(it) } // ny PC-tilkobling erstatter den gamle
                socket.tcpNoDelay = true
                socket.sendBufferSize = SEND_BUFFER
                socket.keepAlive = true
                client = socket
                out = BufferedOutputStream(socket.getOutputStream(), 256 * 1024)
                send(HELLO, 0, 0, helloJson().toByteArray(Charsets.UTF_8))
                Thread({ readLoop(socket) }, "mobilkamera-control-reader").apply { isDaemon = true }.start()
            }
        } catch (_: Exception) {
            // Serveren ble stoppet.
        }
    }

    private fun readLoop(socket: Socket) {
        try {
            val input = DataInputStream(socket.getInputStream().buffered())
            val header = ByteArray(HEADER_SIZE)
            while (true) {
                input.readFully(header)
                val bb = ByteBuffer.wrap(header)
                val type = bb.get()
                bb.get() // flagg
                bb.short // reservert
                val length = bb.int
                bb.long // pts
                if (length < 0 || length > MAX_PAYLOAD) throw IllegalStateException("for stor melding")
                val payload = ByteArray(length)
                input.readFully(payload)
                handle(socket, type, payload)
            }
        } catch (_: EOFException) {
        } catch (_: Exception) {
        }
        dropClient(socket)
    }

    private fun handle(socket: Socket, type: Byte, payload: ByteArray) {
        when (type) {
            START -> if (!streaming) {
                streaming = true
                onStart(socket.inetAddress.hostAddress ?: "?")
            } else {
                onKeyFrameRequest()
            }
            STOP -> if (streaming) {
                streaming = false
                onStop()
            }
            KEYFRAME -> onKeyFrameRequest()
            PING -> send(PING, 0, 0, payload)
            else -> Unit // ukjente meldinger ignoreres (nyere PC-app)
        }
    }

    val isStreaming: Boolean get() = streaming && client != null

    /** Sender ett videobilde. Kalles fra koderens tråd. */
    /**
     * Legger ett videobilde i sendekøen. Kalles fra koderens tråd og venter aldri.
     * Henger nettet etter, kastes gamle bilder og vi ber om et nytt nøkkelbilde,
     * så PC-en alltid viser et ferskt bilde i stedet for å ligge stadig mer bak.
     */
    fun sendVideo(data: ByteArray, isConfig: Boolean, isKey: Boolean, ptsUs: Long) {
        if (!streaming) return
        var flags = 0
        if (isKey) flags = flags or FLAG_KEY
        if (isConfig) flags = flags or FLAG_CONFIG
        val now = System.nanoTime()
        var askForKey = false
        synchronized(lock) {
            if (!isConfig) {
                val oldest = queue.firstOrNull { it.flags and FLAG_CONFIG == 0 }
                if (oldest != null && now - oldest.queuedNs > MAX_QUEUE_AGE_NS) {
                    val before = queue.size
                    queue.removeAll { it.flags and FLAG_CONFIG == 0 }
                    droppedFrames += before - queue.size
                    if (!isKey) {
                        waitingForKey = true
                        askForKey = true
                    }
                }
                if (isKey) waitingForKey = false
                if (waitingForKey) {
                    droppedFrames++
                    return@synchronized
                }
            }
            queue.addLast(Frame(flags, ptsUs, data, now))
            lock.notifyAll()
        }
        if (askForKey) onKeyFrameRequest()
    }

    private fun send(type: Byte, flags: Int, ptsUs: Long, payload: ByteArray, reserved: Int = 0) {
        val o = out ?: return
        val socket = client ?: return
        val header = ByteBuffer.allocate(HEADER_SIZE)
            .put(type).put(flags.toByte()).putShort(reserved.toShort()).putInt(payload.size).putLong(ptsUs)
            .array()
        try {
            synchronized(writeLock) {
                o.write(header)
                o.write(payload)
                o.flush()
            }
        } catch (_: Exception) {
            dropClient(socket)
        }
    }

    @Synchronized
    private fun dropClient(socket: Socket) {
        if (client !== socket) return
        client = null
        out = null
        synchronized(lock) {
            queue.clear()
            waitingForKey = false
        }
        try { socket.close() } catch (_: Exception) {}
        if (streaming) {
            streaming = false
            onStop()
        }
    }

    fun stop() {
        running = false
        synchronized(lock) { lock.notifyAll() }
        client?.let { dropClient(it) }
        try { serverSocket?.close() } catch (_: Exception) {}
    }
}
